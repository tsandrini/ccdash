//! How much of the account's limits was used, and when. A limit is told by
//! a key: [`FIVE_HOUR`](crate::model::FIVE_HOUR),
//! [`SEVEN_DAY`](crate::model::SEVEN_DAY), or the label of a weekly limit
//! of one model or surface (`Fable`). The first two are read off the
//! sessions' status lines, only what is news in them
//! ([`state`](crate::state)); the others come from `/usage`.

use anyhow::Result;
use rusqlite::Connection;

use crate::{
    db::{Id, record::insert},
    hub::machines::MachineRecord,
    model::Limit,
    record,
};

record! {
    /// How much of a limit was used. The limits are the account's, so a
    /// reading is no session's.
    #[derive(Debug, Clone)]
    pub struct ReadingRecord in "limit_readings" [id] {
        pub id: Id<ReadingRecord>,
        pub at: i64,
        /// Which machine told of it; none where that was not noted.
        pub machine_id: Option<Id<MachineRecord>>,
        pub key: String,
        pub used_pct: f64,
        /// When the limit starts anew, in ms; none where it was not told.
        pub resets_at: Option<i64>,
    }
}

/// Stores what `machine` told of the limit `key`.
///
/// # Errors
///
/// The database refuses it.
pub fn put(
    conn: &Connection,
    machine: Option<Id<MachineRecord>>,
    at: i64,
    key: &str,
    limit: &Limit,
) -> Result<()> {
    insert(
        conn,
        &ReadingRecord {
            id: Id::NEW,
            at,
            machine_id: machine,
            key: key.to_owned(),
            used_pct: limit.used_pct,
            resets_at: Some(limit.resets_at * 1000).filter(|at| *at > 0),
        },
    )?;
    Ok(())
}
