//! One request, one connection: the request/response side of the daemon pipe.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::{launch, pipe};

const PROTOCOL_VERSION: u32 = 1;
const STARTUP_WAIT: Duration = Duration::from_secs(10);
const QUICK: Duration = Duration::from_secs(30);
const SLOW: Duration = Duration::from_secs(120);

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Reply {
    Ok { request_id: u64, result: Value },
    Error { request_id: u64, error: ErrorBody },
}

#[derive(Deserialize)]
struct ErrorBody {
    code: String,
    #[serde(default)]
    message: String,
}

pub struct Daemon<'a> {
    cfg: &'a Config,
}

impl<'a> Daemon<'a> {
    pub fn new(cfg: &'a Config) -> Self {
        Daemon { cfg }
    }

    pub fn call(&self, method: &str, payload: Value) -> Result<Value> {
        self.send(method, payload, QUICK)
    }

    /// For requests that make the daemon talk to a website (format probes).
    pub fn call_slow(&self, method: &str, payload: Value) -> Result<Value> {
        self.send(method, payload, SLOW)
    }

    fn send(&self, method: &str, payload: Value, timeout: Duration) -> Result<Value> {
        let file = self.connect()?;
        let id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let request = json!({
            "protocol_version": PROTOCOL_VERSION,
            "request_id": id,
            "method": method,
            "payload": payload,
        });
        let body = serde_json::to_vec(&request).map_err(|e| Error::unavailable(e.to_string()))?;
        let answer = pipe::with_deadline(&file, timeout, |mut f| {
            pipe::write_frame(&mut f, &body)?;
            pipe::read_frame(&mut f)
        })?;
        match serde_json::from_slice::<Reply>(&answer) {
            Ok(Reply::Ok { request_id, result }) if request_id == id => Ok(result),
            Ok(Reply::Error { request_id, error }) if request_id == id => Err(Error::Daemon {
                message: safe_message(&error.message),
                code: error.code,
            }),
            _ => Err(Error::unavailable(
                "PDM sent an answer this program does not understand",
            )),
        }
    }

    /// Connects to the daemon, starting it first when it is not running.
    fn connect(&self) -> Result<std::fs::File> {
        let cfg = self.cfg;
        if let Some(file) = pipe::connect(&cfg.ipc_pipe, &*cfg.check)? {
            return Ok(file);
        }
        launch::start_daemon(&cfg.app_dir)?;
        let deadline = Instant::now() + STARTUP_WAIT;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(250));
            if let Some(file) = pipe::connect(&cfg.ipc_pipe, &*cfg.check)? {
                return Ok(file);
            }
        }
        Err(Error::unavailable(
            "the PDM service was started but did not become ready within 10 seconds",
        ))
    }
}

/// The daemon's messages are meant to be safe, but a link or a local path
/// could still be echoed in one. Keep short plain messages and drop anything
/// that looks like it holds an address or a path.
fn safe_message(message: &str) -> String {
    let plain = message.len() <= 160
        && message.chars().all(|c| c.is_ascii_graphic() || c == ' ')
        && !message.contains(":/")
        && !message.contains(":\\")
        && !message.contains("\\\\")
        && !message.starts_with('/');
    if plain {
        message.to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_with_addresses_or_odd_text_are_dropped() {
        assert_eq!(safe_message("download not found"), "download not found");
        assert_eq!(
            safe_message("media_refused:download_disabled"),
            "media_refused:download_disabled"
        );
        assert_eq!(safe_message("bad https://x.test/a?t=1"), "");
        assert_eq!(safe_message(r"internal error: C:\Users\bob\x"), "");
        assert_eq!(safe_message("internal error: D:/data/x"), "");
        assert_eq!(safe_message(r"cannot open \\server\share"), "");
        assert_eq!(safe_message("/home/bob/.config"), "");
        assert_eq!(safe_message("a/b is fine"), "a/b is fine");
        assert_eq!(safe_message("caf\u{e9}"), "");
        assert_eq!(safe_message(&"a".repeat(161)), "");
    }
}
