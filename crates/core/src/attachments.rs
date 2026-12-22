//! Files in a session's chat, both ways. What Claude looked at or showed
//! ([`Source`]) is sent up by the collector of its machine
//! (`collector::media`). What the owner attaches to a prompt in the panel
//! goes down: a photo of some
//! hardware, a screenshot, a recording, a document. A channel message is
//! text and nothing else, so an attachment travels as a marker in the
//! prompt (`[ccdash-attachment <id>]`); the file itself waits on the hub
//! (`hub::attachments`), and the collector of the session's machine
//! fetches it when the prompt is delivered and puts the local path in the
//! marker's place (`collector::attachments`), which is what Claude reads
//! with its own tools. This module is what both sides share: the row, the
//! marker, the file's kind from its first bytes, the table.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{TS, protocol::Who};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    mime TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    session TEXT,
    workspace TEXT,
    created_at INTEGER NOT NULL,
    fetched_at INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0,
    source TEXT NOT NULL DEFAULT 'panel',
    caption TEXT,
    metadata TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX IF NOT EXISTS attachments_created ON attachments (created_at);
";

/// Columns a database from before them is given.
pub const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("attachments", "source", "TEXT NOT NULL DEFAULT 'panel'"),
    ("attachments", "caption", "TEXT"),
    ("attachments", "metadata", "TEXT NOT NULL DEFAULT '{}'"),
];

/// How a file came to the hub, which also says whose it is: the panel's
/// are the owner's, the others Claude's (`session` says which one's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "AttachmentSource")]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The owner attached it in the panel.
    Panel,
    /// Claude showed it to the owner (`file_show`, `SendUserFile`).
    Shown,
    /// Claude looked at it, and ccdash kept it by itself.
    Seen,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Panel => "panel",
            Source::Shown => "shown",
            Source::Seen => "seen",
        }
    }

    /// The source `s` names.
    pub fn parse(s: &str) -> Option<Self> {
        [Source::Panel, Source::Shown, Source::Seen]
            .into_iter()
            .find(|source| source.as_str() == s)
    }
}

/// A picture a tool call gave Claude, as the call's step in the chat names
/// it: the file follows on its own (`collector::media`), under this id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "SeenPicture")]
pub struct Picture {
    pub id: String,
    pub name: String,
    /// In pixels, when the tool said.
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

/// What a machine says of a file it sends up (`PUT
/// /attachments/-/put/<id>`): JSON in URL-safe base64 in [`SENT_HEADER`], since a
/// name and a caption are any text and the body is the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// The session it is from.
    #[serde(flatten)]
    pub who: Who,
    pub source: Source,
    pub name: String,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub metadata: Map<String, Value>,
}

pub const SENT_HEADER: &str = "x-ccdash-file";

/// Width and height of a PNG, from its header.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let side = |at: usize| {
        let four = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes(four.try_into().ok()?))
    };
    side(16).zip(side(20))
}

/// Where a PostToolUse hook's payload carries the pictures taken out of
/// its `tool_response`.
pub const PICTURES_KEY: &str = "ccdash_pictures";
/// The most pictures of one call that are kept.
pub const PICTURES_MAX: usize = 20;

/// The pictures a hook's payload names, those with an id that is none left out.
pub fn pictures(payload: &Value) -> Vec<Picture> {
    payload[PICTURES_KEY]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| serde_json::from_value::<Picture>(one.clone()).ok())
        .filter(|one| valid_id(&one.id))
        .take(PICTURES_MAX)
        .collect()
}

/// What an attachment is to Claude and to the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "AttachmentKind")]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Claude sees it (PNG, JPEG, GIF, WebP).
    Image,
    Audio,
    Video,
    /// Anything else; a PDF or text Claude reads, the rest it opens with tools.
    File,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Audio => "audio",
            Kind::Video => "video",
            Kind::File => "file",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "image" => Kind::Image,
            "audio" => Kind::Audio,
            "video" => Kind::Video,
            _ => Kind::File,
        }
    }
}

/// A file kept on the hub: attached to a prompt, or from Claude.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Attachment {
    pub id: String,
    /// The file's name as uploaded, made safe (`safe_name`).
    pub name: String,
    pub kind: Kind,
    /// From the file's first bytes, never from what the browser said.
    pub mime: String,
    #[ts(type = "number")]
    pub bytes: u64,
    pub sha256: String,
    /// The session it was attached in, when the panel said, or came from.
    pub session: Option<String>,
    pub workspace: Option<String>,
    pub created_at: i64,
    /// When a collector last fetched it for a session; None: never sent.
    pub fetched_at: Option<i64>,
    /// Kept past `attachments.keep_days` and the quota.
    pub pinned: bool,
    pub source: Source,
    /// What Claude said about a file it showed.
    pub caption: Option<String>,
    /// What else is known of it, for show alone: `width` and `height` (px),
    /// the `tool` it came from, its `path` on the session's machine. What
    /// is filtered, sorted or acted on is a column of its own.
    #[ts(type = "Record<string, unknown>")]
    pub metadata: Map<String, Value>,
    /// When the retention drops it; None when pinned or kept for good.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expires_at: Option<i64>,
    /// A link the panel can show or play it through for a while, without
    /// its token (`/attachments/-/view/<key>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url: Option<String>,
}

const COLUMNS: &str = "id, name, kind, mime, bytes, sha256, session, workspace, created_at, \
    fetched_at, pinned, source, caption, metadata";

fn from_row(r: &Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: Kind::parse(&r.get::<_, String>(2)?),
        mime: r.get(3)?,
        bytes: r.get::<_, i64>(4)?.max(0) as u64,
        sha256: r.get(5)?,
        session: r.get(6)?,
        workspace: r.get(7)?,
        created_at: r.get(8)?,
        fetched_at: r.get(9)?,
        pinned: r.get::<_, i64>(10)? != 0,
        // NOTE: a source from a newer hub reads as the owner's, which is dropped last
        source: Source::parse(&r.get::<_, String>(11)?).unwrap_or(Source::Panel),
        caption: r.get(12)?,
        metadata: serde_json::from_str(&r.get::<_, String>(13)?).unwrap_or_default(),
        expires_at: None,
        url: None,
    })
}

pub fn insert(conn: &Connection, a: &Attachment) -> Result<()> {
    conn.execute(
        "INSERT INTO attachments (id, name, kind, mime, bytes, sha256, session, workspace,
            created_at, fetched_at, pinned, source, caption, metadata)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            a.id,
            a.name,
            a.kind.as_str(),
            a.mime,
            a.bytes as i64,
            a.sha256,
            a.session,
            a.workspace,
            a.created_at,
            a.fetched_at,
            a.pinned,
            a.source.as_str(),
            a.caption,
            serde_json::to_string(&a.metadata)?
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<Attachment>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM attachments WHERE id = ?1"),
            [id],
            from_row,
        )
        .optional()?)
}

/// Every attachment, newest first; `session` narrows to one session's.
pub fn list(conn: &Connection, session: Option<&str>) -> Result<Vec<Attachment>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments WHERE (?1 IS NULL OR session = ?1)
            ORDER BY created_at DESC, id"
    ))?;
    let rows = stmt.query_map([session], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The bytes kept, all attachments together.
pub fn total_bytes(conn: &Connection) -> Result<u64> {
    let total: i64 =
        conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM attachments", [], |r| {
            r.get(0)
        })?;
    Ok(total.max(0) as u64)
}

pub fn set_pinned(conn: &Connection, id: &str, pinned: bool) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE attachments SET pinned = ?2 WHERE id = ?1",
        params![id, pinned],
    )? > 0)
}

pub fn mark_fetched(conn: &Connection, id: &str, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE attachments SET fetched_at = ?2 WHERE id = ?1",
        params![id, now],
    )?;
    Ok(())
}

pub fn remove(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.execute("DELETE FROM attachments WHERE id = ?1", [id])? > 0)
}

/// The ids to drop: unpinned ones made before `before` (None keeps them
/// whatever their age), and as many more unpinned ones as it takes for the
/// rest plus `incoming` bytes to fit `quota` (0: no quota). What Claude
/// only looked at goes first, then the oldest.
pub fn to_evict(
    conn: &Connection,
    before: Option<i64>,
    quota: u64,
    incoming: u64,
) -> Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, bytes, created_at FROM attachments WHERE pinned = 0
            ORDER BY source <> 'seen', created_at, id",
    )?;
    let unpinned: Vec<(String, u64, i64)> = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut total = total_bytes(conn)?.saturating_add(incoming);
    // NOTE: by age first, or a young one would go for room an old one is about to leave
    let (old, young): (Vec<_>, Vec<_>) = unpinned
        .into_iter()
        .partition(|(_, _, created)| before.is_some_and(|t| *created < t));
    let mut out = Vec::new();
    for (id, bytes, _) in old {
        total = total.saturating_sub(bytes);
        out.push(id);
    }
    for (id, bytes, _) in young {
        if quota == 0 || total <= quota {
            break;
        }
        total = total.saturating_sub(bytes);
        out.push(id);
    }
    Ok(out)
}

/// Hex characters of an id (`new_id` on the hub draws them).
pub const ID_LEN: usize = 24;

/// The id of a picture `session` looked at, from its bytes: looked at
/// again it is the same one, and an upload tried twice lands once.
pub fn picture_id(session: &str, bytes: &[u8]) -> String {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    ctx.update(session.as_bytes());
    ctx.update(&[0]);
    ctx.update(bytes);
    let hex: String = ctx
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    hex[..ID_LEN].to_owned()
}

pub fn valid_id(id: &str) -> bool {
    id.len() == ID_LEN && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

const MARKER_OPEN: &str = "[ccdash-attachment ";

/// The marker a prompt carries for attachment `id`; the panel writes them
/// (`web/src/lib/attachments.ts`).
#[cfg(any(test, feature = "testing"))]
pub fn marker(id: &str) -> String {
    format!("{MARKER_OPEN}{id}]")
}

/// The ids of the markers in `text`, in order, each once.
pub fn marked(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARKER_OPEN) {
        let after = &rest[at + MARKER_OPEN.len()..];
        let id = after.get(..ID_LEN).unwrap_or_default();
        if valid_id(id) && after[ID_LEN..].starts_with(']') {
            if !out.iter().any(|seen| seen == id) {
                out.push(id.to_owned());
            }
            rest = &after[ID_LEN + 1..];
        } else {
            rest = after;
        }
    }
    out
}

/// `text` with every marker replaced by what `line` says for its id.
pub fn resolve(text: &str, mut line: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARKER_OPEN) {
        let after = &rest[at + MARKER_OPEN.len()..];
        let id = after.get(..ID_LEN).unwrap_or_default();
        if valid_id(id) && after[ID_LEN..].starts_with(']') {
            out.push_str(&rest[..at]);
            out.push_str(&line(id));
            rest = &after[ID_LEN + 1..];
        } else {
            out.push_str(&rest[..at + MARKER_OPEN.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// What Claude reads where the marker was: the file on its machine.
/// NOTE: the panel finds the id in the path (`…/attachments/<id>/<name>`)
/// to show the file in the chat; keep the two in step (`web/src/lib/attachments.ts`).
pub fn delivered(kind: Kind, path: &str) -> String {
    let what = match kind {
        Kind::Image => "image",
        Kind::Audio => "audio recording, which you cannot hear",
        Kind::Video => "video, which you cannot watch",
        Kind::File => "file",
    };
    format!("[Attached {what}: {path}]")
}

/// What was made of a recording or a video on the session's machine, for
/// Claude to read in the file's stead.
#[derive(Debug, Default, PartialEq)]
pub struct Derived {
    /// The directory of still frames, how many, and the seconds between two.
    pub frames: Option<(String, u32, f64)>,
    /// The file with what is said.
    pub transcript: Option<String>,
    /// What could not be made, and why.
    pub notes: Vec<String>,
}

/// The lines after `delivered` for a recording or a video: where its
/// frames and its words are, or that there are none.
/// NOTE: each starts `[Frames of <id>`, `[Transcript of <id>` or `[Note on
/// <id>`: the panel takes these lines out of the chat by that.
pub fn derived(id: &str, kind: Kind, d: &Derived) -> String {
    let mut out = String::new();
    if let Some((dir, count, step)) = &d.frames {
        out.push_str(&format!(
            "\n[Frames of {id}: {count} stills, one every {step:.1} s from its start to its end, \
            are in {dir}/ as 001.jpg to {count:03}.jpg. Read the ones you need.]"
        ));
    }
    if let Some(path) = &d.transcript {
        out.push_str(&format!(
            "\n[Transcript of {id}: what is said in it is in {path}]"
        ));
    }
    for note in &d.notes {
        out.push_str(&format!("\n[Note on {id}: {note}]"));
    }
    if d.frames.is_none() && d.transcript.is_none() && d.notes.is_empty() {
        let lack = match kind {
            Kind::Video => {
                "no frames or transcript were made of it on this machine; use tools on the file if you have them"
            }
            Kind::Audio => {
                "no transcript was made of it on this machine; use tools on the file if you have them"
            }
            Kind::Image | Kind::File => return out,
        };
        out.push_str(&format!("\n[Note on {id}: {lack}]"));
    }
    out
}

/// What Claude reads when the file could not be put on its machine.
pub fn undelivered(id: &str, why: &str) -> String {
    format!(
        "[An attachment ({id}) did not reach this machine: {why}. Tell the user it is missing.]"
    )
}

/// A file name that is one path component and nothing a shell or a
/// terminal minds: letters, digits, `.`, `_`, `-`; the rest becomes `_`.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut out: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.chars().count() > 120 {
        let ext = out
            .rfind('.')
            .map(|i| out[i..].to_owned())
            .filter(|e| e.len() <= 12);
        out = out.chars().take(100).collect();
        if let Some(ext) = ext {
            out.push_str(&ext);
        }
    }
    if out.is_empty() { "file".into() } else { out }
}

/// The kind and media type of a file from its first bytes. What is not
/// recognised is a plain file, whatever its name says.
pub fn sniff(head: &[u8]) -> (Kind, &'static str) {
    let at = |offset: usize, magic: &[u8]| head.get(offset..offset + magic.len()) == Some(magic);
    if at(0, b"\xff\xd8\xff") {
        return (Kind::Image, "image/jpeg");
    }
    if at(0, b"\x89PNG\r\n\x1a\n") {
        return (Kind::Image, "image/png");
    }
    if at(0, b"GIF87a") || at(0, b"GIF89a") {
        return (Kind::Image, "image/gif");
    }
    if at(0, b"RIFF") && at(8, b"WEBP") {
        return (Kind::Image, "image/webp");
    }
    if at(0, b"RIFF") && at(8, b"WAVE") {
        return (Kind::Audio, "audio/wav");
    }
    if at(0, b"ID3") || at(0, b"\xff\xfb") || at(0, b"\xff\xf3") || at(0, b"\xff\xf2") {
        return (Kind::Audio, "audio/mpeg");
    }
    if at(0, b"fLaC") {
        return (Kind::Audio, "audio/flac");
    }
    if at(0, b"OggS") {
        // NOTE: Ogg holds Opus or Vorbis sound far more often than Theora video
        return (Kind::Audio, "audio/ogg");
    }
    if at(0, b"\x1a\x45\xdf\xa3") {
        // NOTE: a recorder's sound-only WebM has no video track id in its first bytes
        let video = head.windows(5).any(|w| w == b"V_VP8" || w == b"V_VP9")
            || head.windows(5).any(|w| w == b"V_AV1")
            || head.windows(6).any(|w| w == b"V_MPEG");
        return if video {
            (Kind::Video, "video/webm")
        } else {
            (Kind::Audio, "audio/webm")
        };
    }
    if at(4, b"ftyp") {
        let brand = head.get(8..12).unwrap_or_default();
        return match brand {
            b"M4A " | b"M4B " => (Kind::Audio, "audio/mp4"),
            b"qt  " => (Kind::Video, "video/quicktime"),
            b"heic" | b"heix" | b"mif1" | b"heif" => (Kind::File, "image/heic"),
            b"avif" => (Kind::File, "image/avif"),
            _ => (Kind::Video, "video/mp4"),
        };
    }
    if at(0, b"%PDF-") {
        return (Kind::File, "application/pdf");
    }
    if !head.is_empty() && std::str::from_utf8(head).is_ok() && !head.contains(&0) {
        return (Kind::File, "text/plain; charset=utf-8");
    }
    (Kind::File, "application/octet-stream")
}

#[cfg(test)]
mod tests;
