//! The statements of a list. Apart from `list.rs` because they are
//! generic over the row: what a caller compiles of them is compiled again
//! when their line moves (`docs/development.md`, "Where a change lands").

use anyhow::Result;
use rusqlite::{Connection, Row, Statement};

use super::{Choice, List, Page, Spec, Where};

/// Gives `stmt` the values it names, of those `rows` has.
fn bind(stmt: &mut Statement<'_>, rows: &Where) -> Result<()> {
    for (name, value) in &rows.values {
        // NOTE: a count does not name what only the columns or the order do
        if let Some(index) = stmt.parameter_index(name)? {
            stmt.raw_bind_parameter(index, value)?;
        }
    }
    Ok(())
}

/// The page `list` asks for of `from` (a table, or a join) where `rows`
/// holds, and how many rows there are: both of one condition, so a total
/// never counts what the page would not show.
pub fn page<T>(
    conn: &Connection,
    columns: &str,
    from: &str,
    rows: &Where,
    spec: &Spec,
    list: &List,
    mut row: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Page<T>> {
    let holds = rows.sql(None);
    let mut count = conn.prepare_cached(&format!("SELECT COUNT(*) FROM {from} WHERE {holds}"))?;
    bind(&mut count, rows)?;
    let mut counted = count.raw_query();
    let total = match counted.next()? {
        Some(r) => r.get::<_, i64>(0)?,
        None => 0,
    };
    drop(counted);
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {columns} FROM {from} WHERE {holds} ORDER BY {} LIMIT :limit OFFSET :offset",
        list.order_sql(spec)
    ))?;
    bind(&mut stmt, rows)?;
    for (name, value) in [(":limit", list.limit), (":offset", list.offset)] {
        if let Some(index) = stmt.parameter_index(name)? {
            stmt.raw_bind_parameter(index, i64::try_from(value)?)?;
        }
    }
    let mut found = stmt.raw_query();
    let mut items = Vec::new();
    while let Some(r) = found.next()? {
        items.push(row(r)?);
    }
    Ok(Page {
        items,
        total: usize::try_from(total)?,
        limit: list.limit,
        offset: list.offset,
    })
}

/// How many rows each value of `expr` has, under every filter but
/// `filter` itself: the choices of that filter's button.
pub fn facet(
    conn: &Connection,
    from: &str,
    rows: &Where,
    filter: &str,
    expr: &str,
) -> Result<Vec<Choice>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {expr} AS value, COUNT(*) FROM {from} WHERE {} GROUP BY value ORDER BY value",
        rows.sql(Some(filter))
    ))?;
    bind(&mut stmt, rows)?;
    let mut found = stmt.raw_query();
    let mut out = Vec::new();
    while let Some(r) = found.next()? {
        out.push(Choice {
            value: r.get(0)?,
            count: usize::try_from(r.get::<_, i64>(1)?)?,
        });
    }
    Ok(out)
}
