//! Tokens, cache use, API latency, commits, pull requests, edit decisions
//! and active time, from Claude Code's OpenTelemetry export (see `otlp`).

use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, named_params};
use serde::Serialize;

use super::{Bucket, Clock, Uses, percentile};
use crate::{
    TS,
    db::{Record, record::columns},
    samples::HOST,
    telemetry::{ApiRequestRecord, MetricKind, MetricRecord},
    workspace::{IN_SCOPE, Scope},
};

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Telemetry {
    /// Newest record of any range, to tell an idle range from a dead export.
    pub last_at: i64,
    pub requests: u32,
    pub errors: u32,
    pub tokens_input: u64,
    pub tokens_output: u64,
    pub tokens_cache_read: u64,
    pub tokens_cache_write: u64,
    pub cost_usd: f64,
    pub commits: u32,
    pub pull_requests: u32,
    pub active_user_secs: f64,
    pub active_cli_secs: f64,
    /// Most tokens first.
    pub models: Vec<ModelUse>,
    /// `main`, `subagent`, `auxiliary`.
    pub sources: Vec<SourceUse>,
    pub errors_by_status: Vec<(String, u32)>,
    pub edits: Vec<EditUse>,
    /// How tool calls were let through or refused.
    pub decisions: Vec<DecisionUse>,
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ModelUse {
    pub model: String,
    pub requests: u32,
    pub tokens_input: u64,
    pub tokens_output: u64,
    pub tokens_cache_read: u64,
    pub tokens_cache_write: u64,
    pub cost_usd: f64,
    pub p50_ms: Option<i64>,
    pub p95_ms: Option<i64>,
    /// Time to the first token, median.
    pub ttft_p50_ms: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct SourceUse {
    pub source: String,
    pub requests: u32,
    pub tokens: u64,
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct EditUse {
    pub language: String,
    pub accepted: u32,
    pub rejected: u32,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct DecisionUse {
    pub source: String,
    pub decision: String,
    pub count: u32,
}

/// None when Claude Code never sent anything.
pub fn telemetry(
    conn: &Connection,
    scope: &Scope,
    clock: &Clock,
    buckets: &mut [Bucket],
    uses: &mut Uses,
) -> Result<Option<Telemetry>> {
    let last_at: Option<i64> = conn.query_row(
        "SELECT max(at) FROM (SELECT max(at) AS at FROM api_requests
            UNION ALL SELECT max(at) FROM metrics)",
        [],
        |r| r.get(0),
    )?;
    let Some(last_at) = last_at else {
        return Ok(None);
    };
    let mut out = Telemetry {
        last_at,
        ..Telemetry::default()
    };
    requests(conn, scope, clock, buckets, uses, &mut out)?;
    metrics(conn, scope, clock, buckets, &mut out)?;
    Ok(Some(out))
}

/// Adds the requests to the API: the tokens, the models, what failed.
fn requests(
    conn: &Connection,
    scope: &Scope,
    clock: &Clock,
    buckets: &mut [Bucket],
    uses: &mut Uses,
    out: &mut Telemetry,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT x.uuid, {HOST}, {of}
            FROM api_requests s JOIN sessions x ON x.id = s.session_id
            WHERE s.at >= :since AND s.at < :until AND {IN_SCOPE}
            ORDER BY s.at",
        of = columns::<ApiRequestRecord>("s")
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":hosts": scope.hosts_param()},
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                ApiRequestRecord::read_at(r, 2)?,
            ))
        },
    )?;
    let named = |name: Option<String>| name.unwrap_or_else(|| "unknown".to_owned());
    let mut models: BTreeMap<String, (ModelUse, Vec<i64>, Vec<i64>)> = BTreeMap::new();
    let mut sources: BTreeMap<String, (u32, u64)> = BTreeMap::new();
    let mut statuses: BTreeMap<String, u32> = BTreeMap::new();
    for row in rows {
        let (session, host, request) = row?;
        let bucket = &mut buckets[clock.index(request.at)];
        if !request.ok {
            bucket.api_errors += 1;
            out.errors += 1;
            *statuses.entry(named(request.status)).or_default() += 1;
            continue;
        }
        let tokens = [
            request.input_tokens,
            request.output_tokens,
            request.cache_read_tokens,
            request.cache_write_tokens,
        ]
        .map(|n| u64::try_from(n).unwrap_or(0));
        let [input, output, cache_read, cache_write] = tokens;
        let total: u64 = tokens.iter().sum();
        let cost = request.cost_usd.unwrap_or(0.0).max(0.0);
        bucket.api_requests += 1;
        bucket.tokens_input += input;
        bucket.tokens_output += output;
        bucket.tokens_cache_read += cache_read;
        bucket.tokens_cache_write += cache_write;
        out.requests += 1;
        out.tokens_input += input;
        out.tokens_output += output;
        out.tokens_cache_read += cache_read;
        out.tokens_cache_write += cache_write;
        out.cost_usd += cost;
        uses.each(&session, &host, |t| t.tokens += total);
        uses.host(&host).api_requests += 1;
        let model = named(request.model);
        let (m, latencies, ttfts) = models.entry(model.clone()).or_insert_with(|| {
            (
                ModelUse {
                    model,
                    ..ModelUse::default()
                },
                Vec::new(),
                Vec::new(),
            )
        });
        m.requests += 1;
        m.tokens_input += input;
        m.tokens_output += output;
        m.tokens_cache_read += cache_read;
        m.tokens_cache_write += cache_write;
        m.cost_usd += cost;
        latencies.extend(request.ms);
        ttfts.extend(request.ttft_ms);
        let source = sources.entry(named(request.source)).or_default();
        source.0 += 1;
        source.1 += total;
    }
    let total = |m: &ModelUse| {
        m.tokens_input + m.tokens_output + m.tokens_cache_read + m.tokens_cache_write
    };
    out.models = models
        .into_values()
        .map(|(mut m, mut latencies, mut ttfts)| {
            latencies.sort_unstable();
            ttfts.sort_unstable();
            m.p50_ms = percentile(&latencies, 50);
            m.p95_ms = percentile(&latencies, 95);
            m.ttft_p50_ms = percentile(&ttfts, 50);
            m
        })
        .collect();
    out.models.sort_by_key(|m| std::cmp::Reverse(total(m)));
    out.sources = sources
        .into_iter()
        .map(|(source, (requests, tokens))| SourceUse {
            source,
            requests,
            tokens,
        })
        .collect();
    out.sources.sort_by_key(|s| std::cmp::Reverse(s.tokens));
    out.errors_by_status = statuses.into_iter().collect();
    Ok(())
}

/// Adds what is counted beside the requests: decisions, commits, time.
fn metrics(
    conn: &Connection,
    scope: &Scope,
    clock: &Clock,
    buckets: &mut [Bucket],
    out: &mut Telemetry,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {of} FROM metrics s JOIN sessions x ON x.id = s.session_id
            WHERE s.at >= :since AND s.at < :until AND {IN_SCOPE}
            ORDER BY s.at",
        of = columns::<MetricRecord>("s")
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":hosts": scope.hosts_param()},
        |r| MetricRecord::read_at(r, 0),
    )?;
    let named = |name: Option<String>| name.unwrap_or_else(|| "unknown".to_owned());
    let mut edits: BTreeMap<String, EditUse> = BTreeMap::new();
    let mut decisions: BTreeMap<(String, String), u32> = BTreeMap::new();
    for row in rows {
        let metric = row?;
        let bucket = &mut buckets[clock.index(metric.at)];
        let value = metric.value.max(0.0);
        let n = value as u32;
        // NOTE: a kind only a newer ccdash knows counts nowhere
        let Some(kind) = MetricKind::parse(&metric.kind) else {
            continue;
        };
        match kind {
            MetricKind::ToolDecision => {
                *decisions
                    .entry((named(metric.source), named(metric.decision)))
                    .or_default() += 1;
            }
            MetricKind::EditDecision => {
                let edit = edits.entry(named(metric.language)).or_default();
                if metric.decision.as_deref() == Some("reject") {
                    edit.rejected += n;
                } else {
                    edit.accepted += n;
                }
            }
            MetricKind::Commit => {
                bucket.commits += n;
                out.commits += n;
            }
            MetricKind::PullRequest => {
                bucket.pull_requests += n;
                out.pull_requests += n;
            }
            MetricKind::ActiveTime if metric.source.as_deref() == Some("user") => {
                bucket.active_user_secs += value;
                out.active_user_secs += value;
            }
            MetricKind::ActiveTime => {
                bucket.active_cli_secs += value;
                out.active_cli_secs += value;
            }
        }
    }
    out.edits = edits
        .into_iter()
        .map(|(language, e)| EditUse { language, ..e })
        .collect();
    out.edits
        .sort_by_key(|e| std::cmp::Reverse(e.accepted + e.rejected));
    out.decisions = decisions
        .into_iter()
        .map(|((source, decision), count)| DecisionUse {
            source,
            decision,
            count,
        })
        .collect();
    out.decisions.sort_by_key(|d| std::cmp::Reverse(d.count));
    Ok(())
}

#[cfg(test)]
mod tests;
