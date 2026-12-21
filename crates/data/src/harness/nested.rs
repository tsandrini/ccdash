//! A transaction that may stand inside its caller's.
//!
//! Each of the store's deeds runs in a transaction of its own. Where one
//! deed is made of others and all of it is to be kept or nothing (an
//! import: the draft, where it came from, the publish), the caller opens
//! one, and the others, finding it open, take a savepoint in it.

use std::ops::Deref;

use rusqlite::Connection;

/// The savepoint's name; one inside another of the same name is its own.
const NAME: &str = "harness_nested";

/// An open transaction, or a savepoint in the one that was open already:
/// rolled back when it is dropped, kept by [`Nested::commit`].
pub(super) struct Nested<'a> {
    conn: &'a Connection,
    /// Whether it is a transaction of its own.
    own: bool,
    done: bool,
}

/// Opens a transaction on `conn`, or a savepoint where one is open.
///
/// # Errors
///
/// The database's own.
pub(super) fn begin(conn: &Connection) -> rusqlite::Result<Nested<'_>> {
    let own = conn.is_autocommit();
    if own {
        conn.execute_batch("BEGIN")?;
    } else {
        conn.execute_batch(&format!("SAVEPOINT {NAME}"))?;
    }
    Ok(Nested {
        conn,
        own,
        done: false,
    })
}

impl Nested<'_> {
    /// Keeps what was written: for good, or as far as the caller's
    /// transaction is kept.
    ///
    /// # Errors
    ///
    /// The database's own; what was written is then rolled back.
    pub(super) fn commit(mut self) -> rusqlite::Result<()> {
        if self.own {
            self.conn.execute_batch("COMMIT")?;
        } else {
            self.conn.execute_batch(&format!("RELEASE {NAME}"))?;
        }
        self.done = true;
        Ok(())
    }
}

impl Deref for Nested<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Nested<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        // NOTE: a rollback that fails is not heard of: after one of a transaction of its own the
        // next `BEGIN` fails, after a savepoint's what it wrote stays in the transaction around it
        let _ = if self.own {
            self.conn.execute_batch("ROLLBACK")
        } else {
            self.conn
                .execute_batch(&format!("ROLLBACK TO {NAME}; RELEASE {NAME}"))
        };
    }
}
