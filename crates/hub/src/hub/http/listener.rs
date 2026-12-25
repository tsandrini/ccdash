//! The panel's stream as a test hears it. What a test waits for is a thing
//! it was told, never a time: a slow machine (the Windows runner) then only
//! takes longer.

use std::{
    io::{ErrorKind, Read},
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::Value;

/// How long a test waits for what never comes.
const PATIENCE: Duration = Duration::from_secs(20);
/// A stream that said nothing for this long has said what it had to.
const QUIET: Duration = Duration::from_millis(200);

/// What a stream sent so far, and whether the hub ended it.
#[derive(Debug, Default)]
struct Heard {
    bytes: Vec<u8>,
    ended: bool,
}

/// An open stream, read by a thread of its own until the hub ends it.
pub(super) struct Listener {
    heard: Arc<Mutex<Heard>>,
}

impl Listener {
    /// Opens the stream of `bearer` and waits for its snapshot: every
    /// change from here on is told to it.
    ///
    /// # Panics
    ///
    /// The hub refuses the stream or sends no snapshot.
    pub(super) async fn open(addr: SocketAddr, bearer: &str) -> Self {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let (url, bearer) = (
            format!("http://{addr}/api/v1/stream"),
            format!("Bearer {bearer}"),
        );
        let into = heard.clone();
        // NOTE: not one of tokio's: a runtime waits for those when a test ends
        std::thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            let response = agent
                .get(url)
                .header("Authorization", bearer)
                .call()
                .unwrap();
            assert_eq!(response.status().as_u16(), 200);
            let mut reader = response.into_body().into_reader();
            let mut piece = [0u8; 4096];
            loop {
                match reader.read(&mut piece) {
                    Ok(0) => break into.lock().unwrap().ended = true,
                    Ok(n) => into.lock().unwrap().bytes.extend_from_slice(&piece[..n]),
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
        let stream = Self { heard };
        stream.until(|s| !s.events().is_empty()).await;
        assert_eq!(
            stream.events().first().map(|(name, _)| name.as_str()),
            Some("snapshot")
        );
        stream
    }

    /// The whole events it sent, as text.
    pub(super) fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.heard.lock().unwrap().bytes).into_owned();
        // NOTE: the last one may still be on its way
        let whole = text.rfind("\n\n").map_or(0, |at| at + 2);
        text[..whole].to_owned()
    }

    /// The events it sent, as (name, data).
    pub(super) fn events(&self) -> Vec<(String, Value)> {
        self.text()
            .split("\n\n")
            .filter_map(|event| {
                let line = |name: &str| {
                    event
                        .lines()
                        .find_map(|l| l.strip_prefix(name))
                        .map(str::trim)
                };
                Some((
                    line("event:")?.to_owned(),
                    serde_json::from_str(line("data:")?).unwrap_or_default(),
                ))
            })
            .collect()
    }

    /// The updates of `kind` it sent.
    pub(super) fn updates(&self, kind: &str) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter(|(name, update)| name == "update" && update["type"] == kind)
            .map(|(_, update)| update)
            .collect()
    }

    /// Whether the hub ended it.
    pub(super) fn ended(&self) -> bool {
        self.heard.lock().unwrap().ended
    }

    /// Waits until it was told `enough`, or for as long as a test waits
    /// for anything: what is missing then is the test's to say.
    pub(super) async fn until(&self, enough: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !enough(self) && started.elapsed() < PATIENCE {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits until nothing more comes: before a test says what a stream
    /// was not told.
    pub(super) async fn quiet(&self) {
        let started = Instant::now();
        let heard = || self.heard.lock().unwrap().bytes.len();
        let mut before = heard();
        while started.elapsed() < PATIENCE {
            tokio::time::sleep(QUIET).await;
            let now = heard();
            if now == before {
                return;
            }
            before = now;
        }
    }
}
