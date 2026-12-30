//! What the workspace sync moves and costs: the pushes, the git requests
//! by the hour, the large transfers, what the collectors spend, and all of
//! it as the panel's figures.

use anyhow::Result;
use rusqlite::{Connection, params};

use super::{Cost, CostRow, PushRow, RepoSize, TrafficRow, Transfer, WorkspaceStats};
use crate::{
    db::{Id, record::insert},
    hub::machines::{self, MachineRecord},
    record,
    util::now_ms,
};

record! {
    /// A push that moved a machine's snapshot, or merged others' into it.
    #[derive(Debug, Clone)]
    pub struct PushRecord in "workspace_pushes" [id] {
        pub id: Id<PushRecord>,
        pub at: i64,
        /// The unit's path.
        pub unit: String,
        pub machine_id: Id<MachineRecord>,
        /// `snapshot`, or `merge` where it moved more than one ref.
        pub kind: String,
        pub bytes: i64,
    }
}

record! {
    /// A transfer large enough to measure the link by; the last ones.
    #[derive(Debug, Clone)]
    pub struct TransferRecord in "workspace_transfers" [id] {
        pub id: Id<TransferRecord>,
        pub at: i64,
        /// The unit's path.
        pub unit: String,
        pub machine_id: Id<MachineRecord>,
        /// `push` or `fetch`.
        pub kind: String,
        pub bytes: i64,
        pub ms: i64,
    }
}

record! {
    /// A machine's git requests of an hour in one direction.
    #[derive(Debug, Clone)]
    pub struct TrafficRecord in "workspace_traffic" [id] {
        pub id: Id<TrafficRecord>,
        pub machine_id: Id<MachineRecord>,
        /// When the hour began.
        pub hour: i64,
        /// `push` or `fetch`.
        pub kind: String,
        pub requests: i64,
        pub bytes_in: i64,
        pub bytes_out: i64,
        pub ms: i64,
        pub failures: i64,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// What the sync cost a machine in an hour ([`Cost`]).
    #[derive(Debug, Clone)]
    pub struct CostRecord in "workspace_cost" [id] {
        pub id: Id<CostRecord>,
        pub machine_id: Id<MachineRecord>,
        /// When the hour began.
        pub hour: i64,
        pub cpu_ms: i64,
        pub git_cpu_ms: i64,
        pub git_calls: i64,
        pub git_wall_ms: i64,
        pub io_read: i64,
        pub io_write: i64,
        pub passes: i64,
        pub snapshots: i64,
        pub pushes: i64,
        pub fetches: i64,
        pub push_ms: i64,
        pub fetch_ms: i64,
        pub failures: i64,
        /// The most there was in the hour.
        pub rss_kb: i64,
        /// As last reported.
        pub watches: i64,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

/// Pushes are kept this long.
const PUSHES_KEEP_MS: i64 = 90 * DAY_MS;
/// Traffic and cost rows are kept this long.
const STATS_KEEP_MS: i64 = 366 * DAY_MS;
/// Large transfers kept for the throughput view.
const TRANSFERS_KEEP: i64 = 300;
/// A transfer this large counts as a measurement of the link.
pub const TRANSFER_MIN: u64 = 64 << 10;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

/// Records a push of `host` to `unit`, `merge` where it moved more than
/// its own ref, and drops the old ones.
pub(super) fn add_push(
    conn: &Connection,
    unit: &str,
    host: &str,
    merge: bool,
    bytes: u64,
    now: i64,
) -> Result<()> {
    let push = PushRecord {
        id: Id::NEW,
        at: now,
        unit: unit.to_owned(),
        machine_id: machines::reserve(conn, host, now)?,
        kind: if merge { "merge" } else { "snapshot" }.to_owned(),
        bytes: i64::try_from(bytes).unwrap_or(0),
    };
    insert(conn, &push)?;
    conn.execute(
        "DELETE FROM workspace_pushes WHERE at < ?1",
        [now - PUSHES_KEEP_MS],
    )?;
    Ok(())
}

/// The bytes pushed on each of the last `days` days (local dates), over
/// the units `seen` takes.
///
/// # Errors
///
/// The database's own.
pub fn growth(
    conn: &Connection,
    days: i64,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT date(at / 1000, 'unixepoch', 'localtime') AS day, unit, SUM(bytes)
            FROM workspace_pushes WHERE at > ?1 GROUP BY day, unit ORDER BY day",
    )?;
    let rows = stmt.query_map([now_ms() - days * DAY_MS], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut days: Vec<(String, i64)> = Vec::new();
    for row in rows {
        let (day, unit, bytes) = row?;
        if !seen(&unit) {
            continue;
        }
        match days.last_mut() {
            Some((last, sum)) if *last == day => *sum += bytes,
            _ => days.push((day, bytes)),
        }
    }
    Ok(days)
}

/// A host's traffic in one direction since the last flush.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrafficDelta {
    pub requests: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub ms: u64,
    pub failures: u64,
}

/// Adds a host's traffic to its row of the hour.
///
/// # Errors
///
/// The database's own.
pub fn add_traffic(
    conn: &Connection,
    host: &str,
    hour: i64,
    kind: &str,
    d: &TrafficDelta,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO workspace_traffic (machine_id, hour, kind, requests, bytes_in, bytes_out, ms, failures,
                created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
            ON CONFLICT (hour, machine_id, kind) DO UPDATE SET
                requests = requests + ?4, bytes_in = bytes_in + ?5, bytes_out = bytes_out + ?6,
                ms = ms + ?7, failures = failures + ?8, updated_at = ?9",
        params![
            machines::reserve(conn, host, now)?,
            hour,
            kind,
            d.requests as i64,
            d.bytes_in as i64,
            d.bytes_out as i64,
            d.ms as i64,
            d.failures as i64,
            now
        ],
    )?;
    conn.execute(
        "DELETE FROM workspace_traffic WHERE hour < ?1",
        [hour - STATS_KEEP_MS],
    )?;
    Ok(())
}

/// Adds what a host's sync cost (the deltas of its counters, the gauges
/// as reported) to its row of the hour.
///
/// # Errors
///
/// The database's own.
pub fn add_cost(conn: &Connection, host: &str, hour: i64, d: &Cost, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO workspace_cost (machine_id, hour, cpu_ms, git_cpu_ms, git_calls, git_wall_ms, io_read,
                io_write, passes, snapshots, pushes, fetches, push_ms, fetch_ms, failures, rss_kb, watches,
                created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?18)
            ON CONFLICT (hour, machine_id) DO UPDATE SET
                cpu_ms = cpu_ms + ?3, git_cpu_ms = git_cpu_ms + ?4, git_calls = git_calls + ?5,
                git_wall_ms = git_wall_ms + ?6, io_read = io_read + ?7, io_write = io_write + ?8,
                passes = passes + ?9, snapshots = snapshots + ?10, pushes = pushes + ?11,
                fetches = fetches + ?12, push_ms = push_ms + ?13, fetch_ms = fetch_ms + ?14,
                failures = failures + ?15, rss_kb = MAX(rss_kb, ?16), watches = ?17, updated_at = ?18",
        params![
            machines::reserve(conn, host, now)?,
            hour,
            d.cpu_ms as i64,
            d.git_cpu_ms as i64,
            d.git_calls as i64,
            d.git_wall_ms as i64,
            d.io_read as i64,
            d.io_write as i64,
            d.passes as i64,
            d.snapshots as i64,
            d.pushes as i64,
            d.fetches as i64,
            d.push_ms as i64,
            d.fetch_ms as i64,
            d.failures as i64,
            d.rss_kb as i64,
            d.watches as i64,
            now
        ],
    )?;
    conn.execute(
        "DELETE FROM workspace_cost WHERE hour < ?1",
        [hour - STATS_KEEP_MS],
    )?;
    Ok(())
}

/// Records a large transfer; the last [`TRANSFERS_KEEP`] are kept.
///
/// # Errors
///
/// The database's own.
pub fn add_transfer(conn: &Connection, t: &Transfer) -> Result<()> {
    let transfer = TransferRecord {
        id: Id::NEW,
        at: t.at,
        unit: t.unit.clone(),
        machine_id: machines::reserve(conn, &t.host, t.at)?,
        kind: t.kind.clone(),
        bytes: t.bytes as i64,
        ms: t.ms as i64,
    };
    insert(conn, &transfer)?;
    conn.execute(
        "DELETE FROM workspace_transfers WHERE id <= (SELECT MAX(id) FROM workspace_transfers) - ?1",
        [TRANSFERS_KEEP],
    )?;
    Ok(())
}

/// The SQL that turns a millisecond stamp in `col` into its bucket: the
/// hour as it is, or local midnight for daily buckets.
fn bucket_sql(col: &str, daily: bool) -> String {
    if daily {
        format!(
            "CAST(strftime('%s', date({col} / 1000, 'unixepoch', 'localtime'), 'utc') AS INTEGER) * 1000"
        )
    } else {
        format!("({col} / {HOUR_MS}) * {HOUR_MS}")
    }
}

/// Traffic, cost, transfers, pushes and conflicts between `since` and
/// `until` (clamped to a year, hourly buckets up to three days). The
/// transfers, pushes, conflicts and repositories are those of the units
/// `seen` takes, the counts too; traffic and cost are counted per machine
/// and name no unit. `hub_bytes` is the size of all of `repos`.
///
/// # Errors
///
/// The database's own.
pub fn stats(
    conn: &Connection,
    since: i64,
    until: i64,
    repos: Vec<RepoSize>,
    now: i64,
    seen: &dyn Fn(&str) -> bool,
) -> Result<WorkspaceStats> {
    let until = until.min(now);
    let since = since.clamp(until - 366 * DAY_MS, until - HOUR_MS);
    let daily = until - since > 3 * DAY_MS;
    let bucket = bucket_sql("hour", daily);
    let traffic = conn
        .prepare(&format!(
            "SELECT m.name, {bucket} AS b, t.kind, SUM(requests), SUM(bytes_in), SUM(bytes_out), SUM(ms),
                    SUM(failures)
                FROM workspace_traffic t JOIN machines m ON m.id = t.machine_id
                WHERE hour >= ?1 AND hour < ?2 GROUP BY m.id, b, t.kind ORDER BY b, m.name, t.kind"
        ))?
        .query_map([since, until], |r| {
            Ok(TrafficRow {
                host: r.get(0)?,
                at: r.get(1)?,
                kind: r.get(2)?,
                requests: r.get::<_, i64>(3)? as u64,
                bytes_in: r.get::<_, i64>(4)? as u64,
                bytes_out: r.get::<_, i64>(5)? as u64,
                ms: r.get::<_, i64>(6)? as u64,
                failures: r.get::<_, i64>(7)? as u64,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let cost = conn
        .prepare(&format!(
            "SELECT m.name, {bucket} AS b, SUM(cpu_ms), SUM(git_cpu_ms), SUM(git_calls), SUM(git_wall_ms),
                    SUM(io_read), SUM(io_write), SUM(passes), SUM(snapshots), SUM(pushes), SUM(fetches),
                    SUM(push_ms), SUM(fetch_ms), SUM(failures), MAX(rss_kb), MAX(watches)
                FROM workspace_cost c JOIN machines m ON m.id = c.machine_id
                WHERE hour >= ?1 AND hour < ?2 GROUP BY m.id, b ORDER BY b, m.name"
        ))?
        .query_map([since, until], |r| {
            let g = |i: usize| -> rusqlite::Result<u64> { Ok(r.get::<_, i64>(i)? as u64) };
            Ok(CostRow {
                host: r.get(0)?,
                at: r.get(1)?,
                cpu_ms: g(2)?,
                git_cpu_ms: g(3)?,
                git_calls: g(4)?,
                git_wall_ms: g(5)?,
                io_read: g(6)?,
                io_write: g(7)?,
                passes: g(8)?,
                snapshots: g(9)?,
                pushes: g(10)?,
                fetches: g(11)?,
                push_ms: g(12)?,
                fetch_ms: g(13)?,
                failures: g(14)?,
                rss_kb: g(15)?,
                watches: g(16)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let transfers = conn
        .prepare(
            "SELECT m.name, t.unit, t.kind, t.bytes, t.ms, t.at
                FROM workspace_transfers t JOIN machines m ON m.id = t.machine_id
                WHERE t.at >= ?1 AND t.at < ?2 ORDER BY t.at DESC",
        )?
        .query_map([since, until], |r| {
            Ok(Transfer {
                host: r.get(0)?,
                unit: r.get(1)?,
                kind: r.get(2)?,
                bytes: r.get::<_, i64>(3)? as u64,
                ms: r.get::<_, i64>(4)? as u64,
                at: r.get(5)?,
            })
        })?
        .filter(|t| t.as_ref().map_or(true, |t| seen(&t.unit)))
        .take(100)
        .collect::<rusqlite::Result<_>>()?;
    let push_bucket = bucket_sql("p.at", daily);
    let mut pushes: Vec<PushRow> = Vec::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT m.name, {push_bucket} AS b, p.unit, COUNT(*), SUM(p.bytes)
            FROM workspace_pushes p JOIN machines m ON m.id = p.machine_id
            WHERE p.at >= ?1 AND p.at < ?2 GROUP BY m.id, b, p.unit ORDER BY b, m.name"
    ))?;
    let rows = stmt.query_map([since, until], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)? as u64,
            r.get::<_, i64>(4)? as u64,
        ))
    })?;
    for row in rows {
        let (host, at, unit, count, bytes) = row?;
        if !seen(&unit) {
            continue;
        }
        match pushes.last_mut() {
            Some(last) if last.host == host && last.at == at => {
                last.pushes += count;
                last.bytes += bytes;
            }
            _ => pushes.push(PushRow {
                host,
                at,
                pushes: count,
                bytes,
            }),
        }
    }
    let mut conflicts: Vec<(i64, u64)> = Vec::new();
    let conflict_bucket = bucket_sql("created_at", daily);
    let mut stmt = conn.prepare(&format!(
        "SELECT {conflict_bucket} AS b, unit, COUNT(*) FROM workspace_conflicts
            WHERE created_at >= ?1 AND created_at < ?2 GROUP BY b, unit ORDER BY b"
    ))?;
    let rows = stmt.query_map([since, until], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)? as u64,
        ))
    })?;
    for row in rows {
        let (at, unit, count) = row?;
        if !seen(&unit) {
            continue;
        }
        match conflicts.last_mut() {
            Some(last) if last.0 == at => last.1 += count,
            _ => conflicts.push((at, count)),
        }
    }
    let hub_bytes = repos.iter().map(|r| r.bytes).sum();
    let repos: Vec<RepoSize> = repos.into_iter().filter(|r| seen(&r.unit)).collect();
    Ok(WorkspaceStats {
        since,
        until,
        bucket_ms: if daily { DAY_MS } else { HOUR_MS },
        traffic,
        cost,
        transfers,
        pushes,
        conflicts,
        hub_bytes,
        repos,
    })
}

#[cfg(test)]
mod tests;
