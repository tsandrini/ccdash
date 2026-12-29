//! What is measured of a session once a minute while it runs: what its
//! status line says of it, and what its processes take.

use crate::{db::Id, hub::machines::MachineRecord, record, sessions::SessionRecord};

/// The name of the machine a row `s` of a session's numbers counts under,
/// `x` being the session: where that is now, or where the row was taken
/// when only its id is known.
pub(crate) const HOST: &str = "coalesce((SELECT m.name FROM machines m
    WHERE m.id = coalesce(x.machine_id, s.machine_id)), '')";

record! {
    /// What the status line of a session said.
    #[derive(Debug, Clone)]
    pub struct SampleRecord in "samples" [id] {
        pub id: Id<SampleRecord>,
        pub at: i64,
        pub session_id: Id<SessionRecord>,
        /// Where it was: a session can move.
        pub machine_id: Option<Id<MachineRecord>>,
        /// The model's name, `Opus 5.5`.
        pub model: Option<String>,
        /// How much of the context window is used.
        pub context_pct: Option<f64>,
        /// What the session cost so far, as are the lines.
        pub cost_usd: Option<f64>,
        pub lines_added: Option<i64>,
        pub lines_removed: Option<i64>,
    }
}

record! {
    /// What the processes of a session took in a minute.
    #[derive(Debug, Clone)]
    pub struct ProcSampleRecord in "proc_samples" [id] {
        pub id: Id<ProcSampleRecord>,
        pub at: i64,
        pub session_id: Id<SessionRecord>,
        /// Where it was: a session can move.
        pub machine_id: Option<Id<MachineRecord>>,
        /// The average; 100 is one core.
        pub cpu_pct: f64,
        /// The most of the minute.
        pub mem_bytes: i64,
        pub procs: i64,
    }
}

/// Stores a sample of `session` on `host`, both held where there is none;
/// `set` is what it has, as `UPDATE … SET` takes it.
#[cfg(any(test, feature = "testing"))]
pub fn put(conn: &rusqlite::Connection, host: &str, session: &str, at: i64, set: &str) {
    let session = crate::sessions::reserve(conn, session, at).expect("a session's row");
    let machine = crate::hub::machines::reserve_any(conn, host, at).expect("a machine's row");
    let id = crate::db::record::insert(
        conn,
        &SampleRecord {
            id: Id::NEW,
            at,
            session_id: session,
            machine_id: machine,
            model: None,
            context_pct: None,
            cost_usd: None,
            lines_added: None,
            lines_removed: None,
        },
    )
    .expect("a stored sample");
    conn.execute(&format!("UPDATE samples SET {set} WHERE id = ?1"), [id])
        .expect("what the sample has");
}
