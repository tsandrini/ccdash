//! What Claude looks at and shows, on its way to the hub.
//!
//! A tool that gives Claude a picture (Read of one, a browser's
//! screenshot) hands the hook the picture itself, already made as small as
//! Claude gets it. `ccdash emit` takes it out of the payload ([`take`]),
//! writes it to a spool in the state directory and leaves its id in the
//! event; the collector sends the spool to the hub ([`drain`]), which
//! shows it in the session's chat. The bytes are the hook's, never read
//! again from the path: a screenshot written over a moment later is still
//! the one Claude saw, and nothing it did not see leaves the machine.
//!
//! What Claude shows on purpose is a file of any kind: `file_show`
//! ([`show`]) sends it while Claude waits, `SendUserFile` goes through the
//! spool, which then names the file instead of holding it.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, anyhow, bail};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tracing::{debug, info, warn};

use crate::{
    attachments::{
        self as shared, Kind, PICTURES_KEY, PICTURES_MAX, Picture, SENT_HEADER, Sent, Source,
    },
    config::CollectorConfig,
    fsx::{self, ModeExt},
    paths,
    protocol::Who,
    sync::collector::{base_url, hub_http_config},
    util::{expand_env, random_hex, truncate},
};

/// The tool that shows the owner a file.
pub const TOOL: &str = "file_show";
/// The largest picture taken from a hook; Claude Code sends smaller ones.
const PICTURE_MAX: usize = 16 * 1024 * 1024;
/// With this many waiting, nothing takes them (no collector runs here).
const WAITING_MAX: usize = 400;
/// What the spool may hold; past it the oldest go.
const SPOOL_MAX: u64 = 256 * 1024 * 1024;
/// How long a file waits for a hub that is away.
const WAIT_MAX: Duration = Duration::from_secs(7 * 86_400);
/// How long it waits for a hub that does not know its session (yet).
const UNKNOWN_MAX: Duration = Duration::from_secs(3600);
/// One upload may take this long: under what the channel gives the tool.
const SEND_TIMEOUT: Duration = Duration::from_secs(280);
const REPLY_LIMIT: u64 = 64 * 1024;
/// NOTE: both travel in a header, and nginx takes 8 kB of one
const CAPTION_MAX: usize = 500;
const PATH_MAX: usize = 500;

/// The spool: `<id>.json` says what the file is, `<id>.bin` is the file,
/// unless the job names one elsewhere.
pub fn dir(state: &Path) -> PathBuf {
    state.join("media")
}

/// A file waiting in the spool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Job {
    #[serde(flatten)]
    sent: Sent,
    /// The file, when it is not the spool's own.
    #[serde(default)]
    file: Option<PathBuf>,
}

/// Takes the pictures out of a PostToolUse payload's `tool_response`,
/// keeps them in the spool under `state` and names them in the payload
/// ([`PICTURES_KEY`]); a `SendUserFile`'s files are put in the spool too.
/// Every other payload stays as it is.
pub fn take(payload: &mut Value, state: &Path) {
    if payload["hook_event_name"] != "PostToolUse" {
        return;
    }
    let Some(session) = payload["session_id"].as_str().map(str::to_owned) else {
        return;
    };
    let who = Who {
        session: Some(session.clone()),
        pid: None,
        cwd: None,
    };
    if payload["tool_name"] == "SendUserFile" {
        for job in sent_files(payload, &who) {
            // NOTE: an id of its own each time: every showing is its own card
            let kept = random_hex(shared::ID_LEN / 2)
                .map_err(Into::into)
                .and_then(|id| keep(state, &id, &job, None));
            if let Err(e) = kept {
                debug!("a file sent to the user was not kept: {e:#}");
            }
        }
        return;
    }
    let found = images(&payload["tool_response"]);
    if found.is_empty() {
        return;
    }
    let mut named: Vec<Picture> = Vec::new();
    // NOTE: a subagent's steps are not in the chat, so its pictures have no place there
    if payload["agent_id"].is_null() {
        for image in found.into_iter().take(PICTURES_MAX) {
            let Ok(bytes) = STANDARD.decode(image.data) else {
                continue;
            };
            let (kind, mime) = shared::sniff(&bytes[..bytes.len().min(4096)]);
            if kind != Kind::Image || bytes.len() > PICTURE_MAX {
                continue;
            }
            let (width, height) = image.size.or_else(|| shared::png_size(&bytes)).unzip();
            let picture = Picture {
                id: shared::picture_id(&session, &bytes),
                name: picture_name(payload, mime),
                width,
                height,
            };
            if named.iter().any(|p| p.id == picture.id) {
                continue;
            }
            let mut metadata = Map::new();
            metadata.insert("tool".into(), payload["tool_name"].clone());
            if let (Some(w), Some(h)) = (width, height) {
                metadata.insert("width".into(), w.into());
                metadata.insert("height".into(), h.into());
            }
            if let Some(path) = payload["tool_input"]["file_path"].as_str() {
                metadata.insert("path".into(), truncate(path, PATH_MAX).into());
            }
            let job = Job {
                sent: Sent {
                    who: who.clone(),
                    source: Source::Seen,
                    name: picture.name.clone(),
                    caption: None,
                    metadata,
                },
                file: None,
            };
            match keep(state, &picture.id, &job, Some(&bytes)) {
                Ok(()) => named.push(picture),
                Err(e) => debug!("a picture was not kept: {e:#}"),
            }
        }
    }
    if let Value::Object(map) = payload {
        // NOTE: no reader of the event wants the bytes, and they are most of it
        map.remove("tool_response");
        if !named.is_empty() {
            map.insert(PICTURES_KEY.into(), json!(named));
        }
    }
}

/// A picture as a tool's result holds it.
struct Image<'a> {
    data: &'a str,
    size: Option<(u32, u32)>,
}

/// The pictures in a tool's result: Read's own form, or the content blocks
/// of an MCP tool (Claude Code's form of them, or the protocol's).
fn images(response: &Value) -> Vec<Image<'_>> {
    if response["type"] == "image"
        && let Some(data) = response["file"]["base64"].as_str()
    {
        let side = |key: &str| {
            response["file"]["dimensions"][key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
        };
        return vec![Image {
            data,
            size: side("displayWidth").zip(side("displayHeight")),
        }];
    }
    let blocks = response
        .as_array()
        .or_else(|| response["content"].as_array());
    blocks
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "image")
        .filter_map(|block| {
            block["source"]["data"]
                .as_str()
                .or_else(|| block["data"].as_str())
        })
        .map(|data| Image { data, size: None })
        .collect()
}

/// What a picture is called: the file Read opened, else the tool's name,
/// with the ending of what it is now (Claude Code makes a large PNG a JPEG).
fn picture_name(payload: &Value, mime: &str) -> String {
    let ending = match mime {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "png",
    };
    let stem = match payload["tool_input"]["file_path"].as_str() {
        Some(path) => {
            let name = shared::safe_name(path);
            match name.rsplit_once('.') {
                Some((stem, had)) if !stem.is_empty() => {
                    if had.eq_ignore_ascii_case(ending)
                        || (ending == "jpg" && had.eq_ignore_ascii_case("jpeg"))
                    {
                        return name;
                    }
                    stem.to_owned()
                }
                _ => name,
            }
        }
        None => {
            let tool = payload["tool_name"].as_str().unwrap_or("picture");
            shared::safe_name(tool.rsplit("__").next().unwrap_or(tool))
        }
    };
    format!("{stem}.{ending}")
}

/// The files a `SendUserFile` call sent, as jobs that name them: as its
/// result lists them, else as the call asked for them.
fn sent_files(payload: &Value, who: &Who) -> Vec<Job> {
    let asked = &payload["tool_input"];
    let caption = asked["caption"].as_str();
    let listed = payload["tool_response"]["attachments"].as_array();
    let paths: Vec<&str> = match listed {
        Some(list) => list.iter().filter_map(|one| one["path"].as_str()).collect(),
        None => match &asked["files"] {
            Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
            one => one.as_str().into_iter().collect(),
        },
    };
    let cwd = payload["cwd"].as_str();
    paths
        .into_iter()
        .map(|path| crate::collector::reports::resolve(path, cwd))
        .filter(|path| path.is_absolute())
        .take(PICTURES_MAX)
        .map(|path| Job {
            sent: shown(who.clone(), &path, caption, "SendUserFile"),
            file: Some(path),
        })
        .collect()
}

/// What the hub is told of a file Claude shows.
fn shown(who: Who, file: &Path, caption: Option<&str>, tool: &str) -> Sent {
    let path = file.to_string_lossy();
    let mut metadata = Map::new();
    metadata.insert("tool".into(), tool.into());
    metadata.insert("path".into(), truncate(&path, PATH_MAX).into());
    Sent {
        who,
        source: Source::Shown,
        name: shared::safe_name(&path),
        caption: caption.map(|c| truncate(c, CAPTION_MAX)),
        metadata,
    }
}

/// Puts a file in the spool; its `.json` last, which is what makes it a
/// job.
fn keep(state: &Path, id: &str, job: &Job, bytes: Option<&[u8]>) -> Result<()> {
    let dir = dir(state);
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    fsx::set_mode(&dir, 0o700)?;
    if fs::read_dir(&dir)?.count() > 2 * WAITING_MAX {
        bail!("{} is full: does a collector run here?", dir.display());
    }
    if let Some(bytes) = bytes {
        write(&dir, &format!("{id}.bin"), bytes)?;
    }
    write(&dir, &format!("{id}.json"), &serde_json::to_vec(job)?)
}

/// Writes a private file whole, or not at all.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let tmp = dir.join(format!("{name}.{}.part", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    let done = file
        .write_all(bytes)
        .and_then(|()| fs::rename(&tmp, dir.join(name)));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(done?)
}

/// Takes the file `id` out of the spool.
pub fn drop_job(state: &Path, id: &str) {
    if !shared::valid_id(id) {
        return;
    }
    for name in [format!("{id}.json"), format!("{id}.bin")] {
        let _ = fs::remove_file(dir(state).join(name));
    }
}

/// Takes what waits of `session` out of the spool; how many files.
pub fn drop_session(state: &Path, session: &str) -> usize {
    let gone: Vec<String> = waiting(state)
        .into_iter()
        .filter(|w| w.job.sent.who.session.as_deref() == Some(session))
        .map(|w| w.id)
        .collect();
    for id in &gone {
        drop_job(state, id);
    }
    gone.len()
}

/// A job read from the spool.
struct Waiting {
    id: String,
    job: Job,
    since: SystemTime,
    bytes: u64,
}

/// The jobs in the spool, oldest first.
fn waiting(state: &Path) -> Vec<Waiting> {
    let dir = dir(state);
    let mut out: Vec<Waiting> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name
                .strip_suffix(".json")
                .filter(|id| shared::valid_id(id))?;
            let job = serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
            Some(Waiting {
                bytes: fs::metadata(dir.join(format!("{id}.bin"))).map_or(0, |m| m.len()),
                since: entry.metadata().ok()?.modified().ok()?,
                id: id.to_owned(),
                job,
            })
        })
        .collect();
    out.sort_by(|a, b| (a.since, &a.id).cmp(&(b.since, &b.id)));
    out
}

/// Drops what waited too long or has no room, and what a crash left.
fn sweep(state: &Path, now: SystemTime) {
    let age = |at: SystemTime| now.duration_since(at).unwrap_or_default();
    let all = waiting(state);
    let mut total: u64 = all.iter().map(|w| w.bytes).sum();
    let mut kept = std::collections::HashSet::new();
    for one in all {
        if age(one.since) > WAIT_MAX || total > SPOOL_MAX {
            total = total.saturating_sub(one.bytes);
            warn!("{} waited too long for the hub: dropped", one.job.sent.name);
            drop_job(state, &one.id);
        } else {
            kept.insert(one.id);
        }
    }
    for entry in fs::read_dir(dir(state)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let known = kept.contains(name.split('.').next().unwrap_or_default());
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| age(at) > UNKNOWN_MAX);
        // NOTE: a `.bin` is written a moment before its `.json`
        if old && (!known || name.ends_with(".part")) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Why an upload did not land.
#[derive(Debug)]
enum Failed {
    /// The hub is away, or says it cannot now: again later.
    Later(String),
    /// The hub does not know the session: its first event may be on the way.
    Unknown(String),
    /// The hub does not take it.
    Refused(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Later(why) | Self::Unknown(why) | Self::Refused(why) => f.write_str(why),
        }
    }
}

/// Sends what waits to the hub, oldest first; whether something still
/// waits for another try. Blocking.
pub fn drain(cfg: &CollectorConfig, state: &Path) -> bool {
    let now = SystemTime::now();
    sweep(state, now);
    let mut left = false;
    for one in waiting(state) {
        let file = one
            .job
            .file
            .clone()
            .unwrap_or_else(|| dir(state).join(format!("{}.bin", one.id)));
        match send(cfg, &one.id, &one.job.sent, &file) {
            Ok(_) => drop_job(state, &one.id),
            Err(Failed::Later(why)) => {
                debug!("sending {}: {why}", one.job.sent.name);
                return true;
            }
            Err(Failed::Unknown(why)) => {
                if now.duration_since(one.since).unwrap_or_default() > UNKNOWN_MAX {
                    warn!("{} is not kept: {why}", one.job.sent.name);
                    drop_job(state, &one.id);
                } else {
                    left = true;
                }
            }
            Err(Failed::Refused(why)) => {
                info!("{} is not kept: {why}", one.job.sent.name);
                drop_job(state, &one.id);
            }
        }
    }
    left
}

/// `PUT /attachments/-/put/<id>` with `file` as the body; the hub's answer.
fn send(cfg: &CollectorConfig, id: &str, sent: &Sent, file: &Path) -> Result<Value, Failed> {
    let refused = |e: anyhow::Error| Failed::Refused(format!("{e:#}"));
    if !cfg.attachments.enable {
        return Err(Failed::Refused(
            "files are off on this machine ([attachments] enable)".into(),
        ));
    }
    let Some(token_file) = &cfg.hub.token_file else {
        return Err(Failed::Refused(
            "this collector has no hub.token_file, so it cannot send files to the hub".into(),
        ));
    };
    let token_file = PathBuf::from(expand_env(&token_file.to_string_lossy()));
    let token = fs::read_to_string(&token_file)
        .with_context(|| format!("reading {}", token_file.display()))
        .map_err(|e| Failed::Later(format!("{e:#}")))?;
    let body = fs::File::open(file)
        .with_context(|| format!("reading {}", file.display()))
        .map_err(refused)?;
    let about = serde_json::to_vec(sent).map_err(|e| refused(e.into()))?;
    let agent: ureq::Agent = hub_http_config(SEND_TIMEOUT).into();
    let response = agent
        .put(format!("{}/attachments/-/put/{id}", base_url(&cfg.hub.url)))
        .header("Authorization", &format!("Bearer {}", token.trim()))
        .header("Content-Type", "application/octet-stream")
        .header(SENT_HEADER, &URL_SAFE_NO_PAD.encode(about))
        .send(body)
        .map_err(|e| Failed::Later(format!("the hub is unreachable ({e})")))?;
    let status = response.status();
    let body = response
        .into_body()
        .with_config()
        .limit(REPLY_LIMIT)
        .read_to_vec()
        .unwrap_or_default();
    let answer: Option<Value> = serde_json::from_slice(&body).ok();
    if status.is_success() {
        return answer.ok_or_else(|| Failed::Refused("the hub's answer is no answer".into()));
    }
    let said = answer
        .as_ref()
        .and_then(|v| v["error"].as_str())
        .map_or_else(|| format!("the hub answered {status}"), str::to_owned);
    Err(match status.as_u16() {
        404 | 405 if answer.is_none() => {
            Failed::Refused("this hub is from before Claude could show files: update it".into())
        }
        404 => Failed::Unknown(said),
        // NOTE: a full store does not empty by itself; the rest may pass
        507 => Failed::Refused(said),
        401 | 408 | 429 | 500..=599 => Failed::Later(said),
        _ => Failed::Refused(said),
    })
}

/// `file_show`: sends a file to the hub, which shows it in the session's
/// chat. Whether it worked, and the text Claude reads.
pub async fn show(cfg: &CollectorConfig, who: Who, args: &Value) -> (bool, String) {
    match try_show(cfg, who, args).await {
        Ok(text) => (true, text),
        Err(e) => (false, format!("{e:#}")),
    }
}

async fn try_show(cfg: &CollectorConfig, who: Who, args: &Value) -> Result<String> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let path = text("path").context("path is required: the file to show")?;
    let file = crate::collector::reports::resolve(path, who.cwd.as_deref());
    let about = fs::metadata(&file).with_context(|| format!("reading {}", file.display()))?;
    if !about.is_file() {
        bail!("{} is not a file", file.display());
    }
    let sent = shown(who, &file, text("caption"), TOOL);
    let id = random_hex(shared::ID_LEN / 2)?;
    let cfg = cfg.clone();
    let name = sent.name.clone();
    let answer = tokio::task::spawn_blocking(move || send(&cfg, &id, &sent, &file))
        .await
        .context("sending")?
        .map_err(|e| match e {
            Failed::Later(why) => anyhow!("{why}; the file stays here, show it again later"),
            Failed::Unknown(why) | Failed::Refused(why) => anyhow!("{why}"),
        })?;
    let what = match answer["kind"].as_str() {
        Some("image") => "picture",
        Some("audio") => "sound, with a player",
        Some("video") => "video, with a player",
        _ => "file",
    };
    Ok(format!(
        "shown to the user in this session's chat: {name} ({what})"
    ))
}

/// Whether the pictures of a session at `workspace` and `project` are
/// kept, as the hub last said (`ToCollector::KeepPictures`).
#[derive(Debug, Clone, Default)]
pub struct Keep {
    pub on: bool,
    pub places: Vec<(String, Option<String>, bool)>,
}

impl Keep {
    /// The most specific word on it: the project's, the workspace's, the
    /// one for everywhere.
    pub fn at(&self, workspace: Option<&str>, project: Option<&str>) -> bool {
        let said = |project: Option<&str>| {
            self.places
                .iter()
                .find(|(ws, p, _)| Some(ws.as_str()) == workspace && p.as_deref() == project)
                .map(|(_, _, on)| *on)
        };
        project
            .and_then(|p| said(Some(p)))
            .or_else(|| said(None))
            .unwrap_or(self.on)
    }
}

/// How long until what the hub could not take is tried again.
const AGAIN: Duration = Duration::from_secs(30);

/// Sends the spool whenever something was put there (`kick`), at the start
/// and, while something waits, every [`AGAIN`].
pub async fn send_loop(
    cfg: std::sync::Arc<CollectorConfig>,
    kick: std::sync::Arc<tokio::sync::Notify>,
) {
    loop {
        let one = cfg.clone();
        let left = tokio::task::spawn_blocking(move || drain(&one, &paths::state_dir()))
            .await
            .unwrap_or(true);
        if left {
            let _ = tokio::time::timeout(AGAIN, kick.notified()).await;
        } else {
            kick.notified().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x1 PNG's first bytes: enough to be one.
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0rest";
    const JPG: &[u8] = b"\xff\xd8\xff\xe0rest";

    fn state() -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ccdash-media-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn read(bytes: &[u8], path: &str) -> Value {
        json!({
            "hook_event_name": "PostToolUse", "session_id": "s1", "tool_name": "Read",
            "tool_input": {"file_path": path},
            "tool_response": {"type": "image", "file": {
                "base64": STANDARD.encode(bytes), "type": "image/png", "originalSize": 9,
                "dimensions": {"originalWidth": 4000, "originalHeight": 3000,
                    "displayWidth": 2212, "displayHeight": 1659},
            }},
        })
    }

    #[test]
    fn a_picture_read_goes_to_the_spool_and_leaves_its_name_in_the_event() {
        let state = state();
        let mut payload = read(JPG, "/w/shots/big.png");
        take(&mut payload, &state);
        assert!(payload.get("tool_response").is_none());
        let named = shared::pictures(&payload);
        assert_eq!(named.len(), 1);
        // the bytes are a JPEG by now, and the name says so
        assert_eq!(named[0].name, "big.jpg");
        assert_eq!((named[0].width, named[0].height), (Some(2212), Some(1659)));
        let jobs = waiting(&state);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].id, named[0].id);
        assert_eq!(jobs[0].job.sent.source, Source::Seen);
        assert_eq!(jobs[0].job.sent.metadata["path"], "/w/shots/big.png");
        assert_eq!(
            fs::read(dir(&state).join(format!("{}.bin", named[0].id))).unwrap(),
            JPG
        );
        // looked at again it is the same file; in another session another
        take(&mut read(JPG, "/w/shots/big.png"), &state);
        assert_eq!(waiting(&state).len(), 1);
        let mut other = read(JPG, "/w/shots/big.png");
        other["session_id"] = "s2".into();
        take(&mut other, &state);
        assert_eq!(waiting(&state).len(), 2);
        // a private chat's go with it
        assert_eq!(drop_session(&state, "s1"), 1);
        assert_eq!(waiting(&state).len(), 1);
        let _ = fs::remove_dir_all(state);
    }

    #[test]
    fn an_mcp_tools_pictures_are_taken_and_a_subagents_are_not() {
        let state = state();
        let block = json!({"type": "image", "source": {"type": "base64",
            "media_type": "image/png", "data": STANDARD.encode(PNG)}});
        let call = json!({
            "hook_event_name": "PostToolUse", "session_id": "s1",
            "tool_name": "mcp__playwright__browser_take_screenshot", "tool_input": {},
            "tool_response": [{"type": "text", "text": "taken"}, block],
        });
        let mut payload = call.clone();
        take(&mut payload, &state);
        let named = shared::pictures(&payload);
        assert_eq!(named[0].name, "browser_take_screenshot.png");
        assert_eq!((named[0].width, named[0].height), (Some(2), Some(1)));

        let mut sub = call.clone();
        sub["agent_id"] = "a1".into();
        sub["session_id"] = "s2".into();
        take(&mut sub, &state);
        assert!(sub.get(PICTURES_KEY).is_none() && sub.get("tool_response").is_none());
        assert_eq!(waiting(&state).len(), 1);

        // what says it is a picture and is none stays out
        let mut fake = call;
        fake["tool_response"] = json!([{"type": "image", "data": STANDARD.encode("text")}]);
        take(&mut fake, &state);
        assert!(shared::pictures(&fake).is_empty());
        let _ = fs::remove_dir_all(state);
    }

    #[test]
    fn other_results_stay_as_they_are() {
        let state = state();
        for payload in [
            json!({"hook_event_name": "PostToolUse", "session_id": "s", "tool_name": "Bash",
                "tool_response": {"stdout": "ok"}}),
            json!({"hook_event_name": "PreToolUse", "session_id": "s", "tool_name": "Read"}),
            json!({"hook_event_name": "PostToolUse", "session_id": "s", "tool_name": "Read",
                "tool_response": {"type": "text", "file": {"content": "x"}}}),
        ] {
            let mut same = payload.clone();
            take(&mut same, &state);
            assert_eq!(same, payload);
        }
        assert!(!dir(&state).exists());
    }

    #[test]
    fn a_sent_file_is_named_not_copied() {
        // NOTE: a path without a drive is not absolute on Windows
        const ROOT: &str = if cfg!(windows) { r"C:\w" } else { "/w" };
        let state = state();
        let clip = Path::new(ROOT).join("a.mp4");
        let mut payload = json!({
            "hook_event_name": "PostToolUse", "session_id": "s1", "cwd": ROOT, "tool_name": "SendUserFile",
            "tool_input": {"files": ["a.mp4"], "caption": "the clip"},
            "tool_response": {"caption": "the clip", "attachments": [
                {"path": clip, "size": 3}, {"path": "relative.txt"}]},
        });
        // a result of another shape: the call's own words, from where it ran
        let mut other = payload.clone();
        other["tool_response"] = "sent".into();
        let who = Who {
            session: Some("s1".into()),
            pid: None,
            cwd: None,
        };
        let jobs = sent_files(&other, &who);
        assert_eq!(jobs[0].file.as_deref(), Some(clip.as_path()));
        assert_eq!(jobs.len(), 1);
        take(&mut payload, &state);
        let mut jobs = waiting(&state);
        assert_eq!(jobs.len(), 2);
        jobs.sort_by(|a, b| a.job.file.cmp(&b.job.file));
        assert_eq!(
            jobs[1].job.file.as_deref(),
            Some(Path::new(ROOT).join("relative.txt").as_path())
        );
        assert_eq!(jobs[0].job.file.as_deref(), Some(clip.as_path()));
        assert_eq!(jobs[0].job.sent.source, Source::Shown);
        assert_eq!(jobs[0].job.sent.caption.as_deref(), Some("the clip"));
        assert_eq!(jobs[0].bytes, 0);
        let _ = fs::remove_dir_all(state);
    }

    #[test]
    fn the_spool_lets_old_files_go() {
        let state = state();
        take(&mut read(PNG, "/w/a.png"), &state);
        sweep(&state, SystemTime::now());
        assert_eq!(waiting(&state).len(), 1);
        sweep(
            &state,
            SystemTime::now() + WAIT_MAX + Duration::from_secs(60),
        );
        assert_eq!(fs::read_dir(dir(&state)).unwrap().count(), 0);
        let _ = fs::remove_dir_all(state);
    }

    #[test]
    fn the_narrowest_word_on_pictures_counts() {
        let keep = Keep {
            on: true,
            places: vec![
                ("acme".into(), None, false),
                ("acme".into(), Some("shop".into()), true),
            ],
        };
        assert!(keep.at(None, None));
        assert!(keep.at(Some("other"), Some("shop")));
        assert!(!keep.at(Some("acme"), None));
        assert!(!keep.at(Some("acme"), Some("bill")));
        assert!(keep.at(Some("acme"), Some("shop")));
    }

    #[tokio::test]
    async fn what_cannot_be_shown_says_why() {
        let cfg = CollectorConfig::default();
        let who = Who {
            session: Some("s".into()),
            pid: None,
            cwd: Some("/".into()),
        };
        let (ok, text) = show(&cfg, who.clone(), &json!({})).await;
        assert!(!ok && text.contains("path is required"), "{text}");
        let (ok, text) = show(&cfg, who.clone(), &json!({"path": "/no/such.png"})).await;
        assert!(!ok && text.contains("/no/such.png"), "{text}");
        let (ok, text) = show(&cfg, who, &json!({"path": std::env::temp_dir()})).await;
        assert!(!ok && text.contains("not a file"), "{text}");
    }
}
