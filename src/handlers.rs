//! What each tool does. Every call checks the user's switch first, then the
//! arguments, then talks to the daemon.

use std::collections::BTreeSet;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::args::Args;
use crate::config::Config;
use crate::daemon::Daemon;
use crate::error::{Error, Result};
use crate::events::{EventStream, Next};
use crate::ratelimit::RateLimiter;
use crate::sanitize::{self, Quality};
use crate::{launch, settings};

const ADDS_PER_MINUTE: usize = 20;
const FORMAT_LOOKUPS_PER_MINUTE: usize = 10;
const ADDS_LIMIT: &str = "Too many downloads were added in the last minute (limit 20).";
const FORMATS_LIMIT: &str = "Too many format lookups in the last minute (limit 10).";
/// Clients cut a tool call at 60 seconds (Codex does by default), so the whole
/// `add_download` call, the wait for a free dialog and the wait for the
/// answer together, ends within this time.
const CALL_BUDGET: Duration = Duration::from_secs(50);
/// How long `wait_for_download` waits when the caller names no time.
const DEFAULT_WAIT_SECONDS: u64 = 45;
const POLL: Duration = Duration::from_millis(500);
const SLICE: Duration = Duration::from_millis(100);
const MAX_IDS: usize = 100;

/// The source tag of a link added from here. For a link that waits for the
/// user, PDM shows its confirmation dialog with a line saying an AI assistant
/// sent it.
const CAPTURE_SOURCE: &str = "mcp";

/// What older PDM versions understand. They do not know `mcp` and refuse it,
/// but they show the same dialog for a browser link.
const FALLBACK_SOURCE: &str = "chrome";

/// How long a call waits for the user to answer another link before it gives
/// up. The answer to the call's own link gets what is left of `CALL_BUDGET`.
const PENDING_WAIT: Duration = Duration::from_secs(20);

const BUSY_PDM: &str = "PDM is waiting for the user to answer another download; try again later.";

/// Lets a long wait notice that the client cancelled or went away.
pub trait Interrupt {
    fn interrupted(&mut self) -> bool;

    /// Tells which request is being answered, so that only a cancellation
    /// that names it counts. `None` once the request is done.
    fn serving(&mut self, _request: Option<&Value>) {}
}

pub struct Handlers {
    adds: RateLimiter,
    format_lookups: RateLimiter,
    pending_wait: Duration,
    call_budget: Duration,
}

#[derive(Deserialize)]
struct Row {
    id: u64,
    url: String,
    filename: String,
    status: String,
    #[serde(default)]
    total_bytes: Option<i64>,
    #[serde(default)]
    downloaded_bytes: i64,
    #[serde(default)]
    created_at: i64,
    #[serde(default)]
    failure_category: Option<String>,
}

#[derive(Deserialize)]
struct Detail {
    id: u64,
    filename: String,
    status: String,
    #[serde(default)]
    downloaded_bytes: i64,
    #[serde(default)]
    total_size: Option<i64>,
    #[serde(default)]
    download_kind: String,
}

impl Default for Handlers {
    fn default() -> Self {
        Self::new()
    }
}

impl Handlers {
    pub fn new() -> Self {
        Self::with_waits(PENDING_WAIT, CALL_BUDGET)
    }

    /// Like `new`, with a different time to wait for the user to answer a
    /// link that is already on screen. Meant for tests.
    pub fn with_pending_wait(pending_wait: Duration) -> Self {
        Self::with_waits(pending_wait, CALL_BUDGET)
    }

    /// Like `new`, with different times for the wait for a free dialog and
    /// for the whole `add_download` call. Meant for tests.
    pub fn with_waits(pending_wait: Duration, call_budget: Duration) -> Self {
        Handlers {
            adds: RateLimiter::new(ADDS_PER_MINUTE, Duration::from_secs(60)),
            format_lookups: RateLimiter::new(FORMAT_LOOKUPS_PER_MINUTE, Duration::from_secs(60)),
            pending_wait,
            call_budget,
        }
    }

    pub fn call(
        &mut self,
        cfg: &Config,
        intr: &mut dyn Interrupt,
        name: &str,
        args: Option<&Value>,
    ) -> Result<Value> {
        let gate = settings::read(&cfg.settings_path, &cfg.app_dir);
        if !gate.enabled {
            return Err(Error::Disabled);
        }
        let daemon = Daemon::new(cfg);
        match name {
            "add_download" => self.add_download(cfg, &daemon, intr, args, gate.auto_confirm),
            "list_formats" => self.list_formats(&daemon, args),
            "add_playlist" => self.add_playlist(&daemon, args, gate.auto_confirm),
            "list_downloads" => list_downloads(&daemon, args),
            "get_download" => get_download(cfg, &daemon, args),
            "wait_for_download" => wait_for_download(cfg, &daemon, intr, args),
            "pause_downloads" => pause_downloads(&daemon, args),
            "resume_downloads" => resume_downloads(&daemon, args),
            "remove_downloads" => remove_downloads(&daemon, args),
            "get_statistics" => get_statistics(&daemon, args),
            "list_queues" => list_queues(&daemon, args),
            "start_queue" => set_queue(&daemon, args, true),
            "stop_queue" => set_queue(&daemon, args, false),
            "set_speed_limit" => set_speed_limit(&daemon, args),
            "show_pdm" => show_pdm(cfg, args),
            _ => Err(Error::invalid("unknown tool")),
        }
    }

    fn count_add(&mut self) -> Result<()> {
        if self.adds.allow(Instant::now()) {
            Ok(())
        } else {
            Err(Error::RateLimited(ADDS_LIMIT))
        }
    }

    fn list_formats(&mut self, daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
        let a = Args::new(args, &["url"])?;
        let url = &sanitize::validate_url(a.required_text("url", sanitize::MAX_URL_BYTES)?)?;
        if !self.format_lookups.allow(Instant::now()) {
            return Err(Error::RateLimited(FORMATS_LIMIT));
        }
        let probe = daemon.call_slow("probe_media_formats", json!({"url": url}))?;

        let formats = probe["formats"].as_array().cloned().unwrap_or_default();
        let heights: BTreeSet<u64> = formats
            .iter()
            .filter_map(|f| f["height"].as_u64())
            .collect();
        let audio = formats
            .iter()
            .any(|f| f["is_audio_only"].as_bool() == Some(true));
        Ok(json!({
            "duration_seconds": probe["duration_secs"],
            "heights": heights,
            "audio_available": audio,
            "site_data": {"title": sanitize::site_value(&probe["title"])},
        }))
    }

    fn add_download(
        &mut self,
        cfg: &Config,
        daemon: &Daemon,
        intr: &mut dyn Interrupt,
        args: Option<&Value>,
        auto_confirm: bool,
    ) -> Result<Value> {
        let a = Args::new(args, &["url", "filename", "quality"])?;
        let url = &sanitize::validate_url(a.required_text("url", sanitize::MAX_URL_BYTES)?)?;
        let filename = a
            .text("filename", 1024)?
            .map(sanitize::filename)
            .transpose()?;
        let quality = a.raw("quality").map(Quality::parse).transpose()?;
        // Nobody sees the name before an automatic download starts, so a link
        // that ends in a program file still goes to the user.
        if auto_confirm && sanitize::refuse_executable_link(url).is_ok() {
            return self.add_without_dialog(daemon, url, filename.as_deref(), quality);
        }
        self.add_with_dialog(cfg, daemon, intr, url, filename.as_deref(), quality)
    }

    /// Creates the row straight away, so no confirmation window opens. PDM's
    /// queue decides when it starts: at once when the queue is running and has
    /// a free slot, otherwise in its turn.
    fn add_without_dialog(
        &mut self,
        daemon: &Daemon,
        url: &str,
        filename: Option<&str>,
        quality: Option<Quality>,
    ) -> Result<Value> {
        self.count_add()?;
        let reply = match quality {
            Some(quality) => {
                let item = json!({"url": url, "title": filename, "index": 1});
                add_playlist_rows(daemon, &[item], Some(quality), None, false)?
            }
            None => add_file_row(daemon, url, filename)?,
        };
        let download_id = reply["added"][0]
            .as_u64()
            .ok_or_else(|| Error::unavailable("PDM did not return a download id"))?;
        let state = detail(daemon, download_id).map(|d| d.status).ok();
        Ok(json!({
            "status": "confirmed",
            "download_id": download_id,
            "state": state,
        }))
    }

    fn add_with_dialog(
        &mut self,
        cfg: &Config,
        daemon: &Daemon,
        intr: &mut dyn Interrupt,
        url: &str,
        filename: Option<&str>,
        quality: Option<Quality>,
    ) -> Result<Value> {
        let started = Instant::now();
        // PDM keeps one pending link; adding another would replace the one the
        // user is looking at.
        wait_for_free_dialog(cfg, daemon, intr, self.pending_wait)?;
        let known_ids = highest_id(daemon)?;
        self.count_add()?;

        let since = unix_millis().saturating_sub(2_000);
        let capture = capture_link(daemon, url, filename, quality)?;
        if let Err(e) = launch::start_ui(&cfg.app_dir, true) {
            let _ = daemon.call("cancel_capture", json!({"capture_id": capture}));
            return Err(e);
        }
        let sent = Sent {
            capture,
            url,
            since,
            known_ids,
        };
        // The answer gets what is left of the call's time.
        await_decision(daemon, intr, &sent, started + self.call_budget)
    }

    fn add_playlist(
        &mut self,
        daemon: &Daemon,
        args: Option<&Value>,
        auto_confirm: bool,
    ) -> Result<Value> {
        let a = Args::new(args, &["url", "quality", "max_items"])?;
        let url = &sanitize::validate_url(a.required_text("url", sanitize::MAX_URL_BYTES)?)?;
        let quality = a.raw("quality").map(Quality::parse).transpose()?;
        let max_items = a.int("max_items", 1, 200)?.unwrap_or(50) as usize;
        if !auto_confirm {
            return Err(Error::Refused(
                "Playlists cannot be confirmed one by one. Ask the user to turn on \
                 auto-confirm in PDM Settings (MCP / AI agents) to add a playlist."
                    .to_string(),
            ));
        }
        if self.adds.room(Instant::now()) == 0 {
            return Err(Error::RateLimited(ADDS_LIMIT));
        }

        let listing = daemon.call_slow("probe_playlist", json!({"url": url}))?;
        let title = listing["title"].as_str().map(str::to_string);
        let entries = listing["entries"].as_array().cloned().unwrap_or_default();
        let mut items: Vec<Value> = entries
            .iter()
            .filter(|e| e["available"].as_bool().unwrap_or(true))
            .filter_map(|e| {
                let link = sanitize::validate_url(e["url"].as_str()?).ok()?;
                sanitize::refuse_executable_link(&link).ok()?;
                Some(json!({"url": link, "title": e["title"], "index": e["index"]}))
            })
            .take(max_items)
            .collect();
        if items.is_empty() {
            return Err(Error::invalid("the playlist has no downloadable videos"));
        }
        // Every video counts as one add, so a playlist cannot get around the
        // limit; what does not fit is left out.
        let wanted = items.len();
        let queued = self.adds.allow_up_to(Instant::now(), wanted);
        if queued == 0 {
            return Err(Error::RateLimited(ADDS_LIMIT));
        }
        items.truncate(queued);

        let reply = add_playlist_rows(daemon, &items, quality, title.as_deref(), true)?;
        let added = reply["added"].as_array().cloned().unwrap_or_default();
        Ok(json!({
            "added": added.len(),
            "download_ids": added,
            "rejected": reply["rejected"],
            "requested": queued,
            "skipped_for_rate_limit": wanted - queued,
            "playlist_truncated": listing["truncated"].as_bool().unwrap_or(false)
                || entries.len() > queued,
            "site_data": {"playlist_title": title.as_deref().map(sanitize::site_text)},
        }))
    }
}

/// Older PDM versions parse the source into a fixed list and answer an
/// unknown one with `INVALID_REQUEST` and the parser's own text, which names
/// the unknown value. Both must match, so that any other refusal is passed on.
fn is_unknown_source(err: &Error) -> bool {
    let Error::Daemon { code, message } = err else {
        return false;
    };
    code == "INVALID_REQUEST" && message.contains(&format!("unknown variant `{CAPTURE_SOURCE}`"))
}

/// Creates the pending capture. Returns its id.
fn capture_link(
    daemon: &Daemon,
    url: &str,
    filename: Option<&str>,
    quality: Option<Quality>,
) -> Result<u64> {
    let send = |source: &str| {
        let reply = daemon.call(
            "add_download",
            json!({
                "url": url,
                "filename": filename,
                "save_path": null,
                "referrer": null,
                "capture_id": null,
                "source": source,
                "media_hint": false,
                "media_format": quality.map(Quality::selector),
                "media_format_label": quality.map(Quality::label),
            }),
        )?;
        reply["capture_id"]
            .as_u64()
            .ok_or_else(|| Error::unavailable("PDM did not return a capture id"))
    };
    send(CAPTURE_SOURCE).or_else(|e| {
        if is_unknown_source(&e) {
            send(FALLBACK_SOURCE)
        } else {
            Err(e)
        }
    })
}

/// Adds one plain file as a queued row. The daemon matches `filenames` to
/// links by the trimmed link, and `url` has no surrounding blanks.
fn add_file_row(daemon: &Daemon, url: &str, filename: Option<&str>) -> Result<Value> {
    let filenames: Map<String, Value> = filename
        .map(|name| (url.to_string(), json!(name)))
        .into_iter()
        .collect();
    daemon.call(
        "add_downloads_batch",
        json!({
            "urls": [url],
            "source": CAPTURE_SOURCE,
            "filenames": filenames,
            "hold": false,
        }),
    )
}

/// Adds media downloads as queued rows, one per item.
fn add_playlist_rows(
    daemon: &Daemon,
    items: &[Value],
    quality: Option<Quality>,
    folder_name: Option<&str>,
    number_files: bool,
) -> Result<Value> {
    daemon.call(
        "add_playlist_downloads",
        json!({
            "items": items,
            "media_format": quality.map(Quality::selector),
            "media_format_label": quality.map(Quality::label),
            "save_dir": null,
            "folder_name": folder_name,
            "number_files": number_files,
            "hold": false,
            "source": CAPTURE_SOURCE,
        }),
    )
}

/// Waits while another link is on screen for the user to answer. That link is
/// never cancelled or replaced from here. PDM's window is asked to come up
/// once, so the user can see what there is to answer.
fn wait_for_free_dialog(
    cfg: &Config,
    daemon: &Daemon,
    intr: &mut dyn Interrupt,
    limit: Duration,
) -> Result<()> {
    let deadline = Instant::now() + limit;
    let mut window_requested = false;
    loop {
        let busy = match daemon.call("get_active_capture", json!({})) {
            Ok(active) if active["capture"].is_null() => return Ok(()),
            Ok(_) => {
                if !window_requested {
                    window_requested = true;
                    let _ = launch::start_ui(&cfg.app_dir, true);
                }
                None
            }
            // A busy moment is not an answer; keep looking until the time is up.
            Err(Error::Unavailable(msg)) => Some(msg),
            Err(e) => return Err(e),
        };
        if Instant::now() >= deadline {
            return Err(match busy {
                Some(msg) => Error::Unavailable(msg),
                None => Error::Refused(BUSY_PDM.to_string()),
            });
        }
        pause(intr, POLL)?;
    }
}

/// What was sent to PDM for confirmation, to recognise the answer by.
struct Sent<'a> {
    capture: u64,
    url: &'a str,
    /// Time before the link was sent, in Unix milliseconds.
    since: i64,
    /// The highest download id that existed before the link was sent.
    known_ids: u64,
}

/// Waits for the user to answer the confirmation dialog. The daemon has no
/// event that ties a capture to the download made from it, so the answer is
/// read from state: once the capture is no longer the pending one, a new row
/// for the same link means "confirmed", no such row "declined".
fn await_decision(
    daemon: &Daemon,
    intr: &mut dyn Interrupt,
    sent: &Sent,
    deadline: Instant,
) -> Result<Value> {
    while Instant::now() < deadline {
        // The link is already waiting in PDM, so a moment when the service
        // cannot be reached must not end the wait.
        match daemon.call("get_active_capture", json!({})) {
            Ok(active) if active["capture"]["id"].as_u64() != Some(sent.capture) => {
                return decide(daemon, sent);
            }
            Ok(_) | Err(Error::Unavailable(_)) => {}
            Err(e) => return Err(e),
        }
        pause(intr, POLL)?;
    }
    Ok(json!({
        "status": "awaiting_confirmation",
        "capture_id": sent.capture,
        "note": "The user has not answered in the PDM window yet. The link stays there.",
    }))
}

fn decide(daemon: &Daemon, sent: &Sent) -> Result<Value> {
    let made = rows_with_retry(daemon)?
        .into_iter()
        .filter(|r| r.url == sent.url && r.created_at >= sent.since && r.id > sent.known_ids)
        .max_by_key(|r| r.id);
    Ok(match made {
        Some(row) => {
            json!({"status": "confirmed", "capture_id": sent.capture, "download_id": row.id})
        }
        None => {
            // The link may still be waiting behind a newer one. Withdraw it so
            // that "declined" is true and it cannot be confirmed later.
            let _ = daemon.call("cancel_capture", json!({"capture_id": sent.capture}));
            json!({"status": "declined", "capture_id": sent.capture})
        }
    })
}

fn highest_id(daemon: &Daemon) -> Result<u64> {
    Ok(rows(daemon)?.iter().map(|r| r.id).max().unwrap_or(0))
}

/// The answer to the user's decision must not be lost to a busy moment.
fn rows_with_retry(daemon: &Daemon) -> Result<Vec<Row>> {
    let mut attempts = 0;
    loop {
        match rows(daemon) {
            Err(Error::Unavailable(_)) if attempts < 4 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(500));
            }
            other => return other,
        }
    }
}

fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Sleeps for `total`, but wakes early when the client cancels.
fn pause(intr: &mut dyn Interrupt, total: Duration) -> Result<()> {
    let end = Instant::now() + total;
    while Instant::now() < end {
        if intr.interrupted() {
            return Err(Error::Cancelled);
        }
        thread::sleep(SLICE.min(end - Instant::now()));
    }
    Ok(())
}

fn rows(daemon: &Daemon) -> Result<Vec<Row>> {
    let reply = daemon.call("list_downloads", json!({}))?;
    serde_json::from_value(reply["downloads"].clone()).map_err(|_| {
        Error::unavailable("PDM sent a download list this program does not understand")
    })
}

fn detail(daemon: &Daemon, id: u64) -> Result<Detail> {
    let reply = daemon.call("get_download", json!({"download_id": id}))?;
    serde_json::from_value(reply["download"].clone())
        .map_err(|_| Error::unavailable("PDM sent a download this program does not understand"))
}

fn percent(done: i64, total: Option<i64>) -> Value {
    match total {
        Some(t) if t > 0 => {
            json!(((done.max(0) as f64 / t as f64 * 1000.0).round() / 10.0).min(100.0))
        }
        _ => Value::Null,
    }
}

fn list_downloads(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    let a = Args::new(args, &["status", "search", "limit"])?;
    let status = a.text("status", 16)?;
    if let Some(s) = status {
        if ![
            "queued",
            "downloading",
            "paused",
            "completed",
            "failed",
            "cancelled",
        ]
        .contains(&s)
        {
            return Err(Error::invalid(
                "status is not one of the known download states",
            ));
        }
    }
    let search = a.text("search", 200)?.map(str::to_lowercase);
    let limit = a.int("limit", 1, 200)?.unwrap_or(50) as usize;

    let mut matching: Vec<Row> = rows(daemon)?
        .into_iter()
        .filter(|r| status.is_none_or(|s| r.status == s))
        .filter(|r| {
            search
                .as_ref()
                .is_none_or(|s| r.filename.to_lowercase().contains(s))
        })
        .collect();
    matching.sort_by_key(|r| std::cmp::Reverse(r.id));
    let total = matching.len();
    let downloads: Vec<Value> = matching
        .into_iter()
        .take(limit)
        .map(|r| {
            json!({
                "id": r.id,
                "status": r.status,
                "percent": percent(r.downloaded_bytes, r.total_bytes),
                "downloaded_bytes": r.downloaded_bytes,
                "total_bytes": r.total_bytes,
                "failure": r.failure_category,
                "site_data": {
                    "filename": sanitize::site_text(&r.filename),
                    "url": sanitize::redact_url(&r.url),
                },
            })
        })
        .collect();
    Ok(json!({"total_matching": total, "downloads": downloads}))
}

/// Progress of one download as returned to the agent: no path, no link.
fn describe(d: &Detail, speed: Option<u64>) -> Value {
    let remaining = d.total_size.map(|t| (t - d.downloaded_bytes).max(0) as u64);
    let eta = match (speed, remaining) {
        (Some(s), Some(r)) if s > 0 && d.status == "downloading" => json!(r.div_ceil(s)),
        _ => Value::Null,
    };
    json!({
        "id": d.id,
        "site_data": {"filename": sanitize::site_text(&d.filename)},
        "status": d.status,
        "kind": if d.download_kind == "media" { "video" } else { "file" },
        "percent": percent(d.downloaded_bytes, d.total_size),
        "downloaded_bytes": d.downloaded_bytes,
        "total_bytes": d.total_size,
        "speed_bytes_per_second": speed,
        "eta_seconds": eta,
    })
}

fn failure_of(daemon: &Daemon, id: u64) -> Option<String> {
    rows(daemon)
        .ok()?
        .into_iter()
        .find(|r| r.id == id)
        .and_then(|r| r.failure_category)
}

fn get_download(cfg: &Config, daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    let a = Args::new(args, &["id"])?;
    let id = a.id("id")?;
    let d = detail(daemon, id)?;
    let speed = (d.status == "downloading")
        .then(|| sample_speed(cfg, id))
        .flatten();
    let mut out = describe(&d, speed);
    if d.status == "failed" {
        out["failure"] = json!(failure_of(daemon, id));
    }
    Ok(out)
}

/// The current speed is not part of a download's record; it only travels in
/// progress events, so listen briefly for one.
fn sample_speed(cfg: &Config, id: u64) -> Option<u64> {
    let events = EventStream::open(cfg).ok()?;
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        if let Next::Event(e) = events.next(Duration::from_millis(100)) {
            if e["type"] == "download_progress" && e["payload"]["download_id"].as_u64() == Some(id)
            {
                return e["payload"]["speed_bps"].as_u64();
            }
        }
    }
    None
}

fn wait_for_download(
    cfg: &Config,
    daemon: &Daemon,
    intr: &mut dyn Interrupt,
    args: Option<&Value>,
) -> Result<Value> {
    let a = Args::new(args, &["id", "timeout_seconds"])?;
    let id = a.id("id")?;
    let timeout = Duration::from_secs(
        a.int("timeout_seconds", 1, 1800)?
            .map_or(DEFAULT_WAIT_SECONDS, |n| n as u64),
    );

    let started = Instant::now();
    let finish = |d: &Detail, timed_out: bool| {
        let mut out = describe(d, None);
        out["timed_out"] = json!(timed_out);
        out["waited_seconds"] = json!(started.elapsed().as_secs());
        if d.status == "failed" {
            out["failure"] = json!(failure_of(daemon, id));
        }
        out
    };

    let mut current = detail(daemon, id)?;
    if is_settled(&current.status) {
        return Ok(finish(&current, false));
    }
    // Events are preferred; without them the state is polled instead.
    let mut events = EventStream::open(cfg).ok();
    let mut last_check = Instant::now();
    while started.elapsed() < timeout {
        if intr.interrupted() {
            return Err(Error::Cancelled);
        }
        let mut check_now = false;
        match &events {
            Some(stream) => match stream.next(SLICE) {
                Next::Event(e) => check_now = ends_download(&e, id),
                Next::Idle => {}
                Next::Closed => events = None,
            },
            None => thread::sleep(SLICE),
        }
        let every = if events.is_some() {
            Duration::from_secs(5)
        } else {
            Duration::from_secs(2)
        };
        if check_now || last_check.elapsed() >= every {
            last_check = Instant::now();
            match detail(daemon, id) {
                Ok(d) => {
                    current = d;
                    if is_settled(&current.status) {
                        return Ok(finish(&current, false));
                    }
                }
                Err(e @ Error::Daemon { .. }) if check_now => return Err(e),
                Err(_) => {}
            }
        }
    }
    Ok(finish(&current, true))
}

fn is_settled(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "cancelled" | "paused")
}

fn ends_download(event: &Value, id: u64) -> bool {
    matches!(
        event["type"].as_str(),
        Some(
            "download_completed"
                | "download_failed"
                | "download_cancelled"
                | "download_paused"
                | "download_removed"
        )
    ) && event["payload"]["download_id"].as_u64() == Some(id)
}

/// Runs `each` for every id, reporting success or the reason per id. Only a
/// refusal (by the daemon or by this program) is reported per id; a lost
/// connection ends the whole call.
fn per_id(ids: &[u64], mut each: impl FnMut(u64) -> Result<Value>) -> Result<Value> {
    let mut results = Vec::with_capacity(ids.len());
    for &id in ids {
        match each(id) {
            Ok(r) => results.push(json!({"id": id, "ok": true, "result": r})),
            Err(e @ (Error::Daemon { .. } | Error::Refused(_))) => {
                results.push(json!({"id": id, "ok": false, "error": e.to_string()}))
            }
            Err(e) => return Err(e),
        }
    }
    Ok(json!({"results": results}))
}

/// `ids` or `all`, exactly one of them.
fn target(a: &Args) -> Result<Option<Vec<u64>>> {
    let ids = a.ids("ids", MAX_IDS)?;
    let all = a.flag("all")?.unwrap_or(false);
    match (ids, all) {
        (Some(ids), false) => Ok(Some(ids)),
        (None, true) => Ok(None),
        _ => Err(Error::invalid("give either a list of ids or all=true")),
    }
}

fn pause_downloads(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    let a = Args::new(args, &["ids", "all"])?;
    match target(&a)? {
        None => daemon.call("pause_all", json!({})),
        Some(ids) => per_id(&ids, |id| {
            let r = daemon.call("pause_download", json!({"download_id": id}))?;
            Ok(r["status"].clone())
        }),
    }
}

fn resume_downloads(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    let a = Args::new(args, &["ids", "all"])?;
    match target(&a)? {
        None => daemon.call("resume_all", json!({})),
        Some(ids) => per_id(&ids, |id| {
            let r = daemon.call(
                "resume_download",
                json!({"download_id": id, "explicit_user_start": false}),
            )?;
            Ok(r["status"].clone())
        }),
    }
}

/// The payload that removes a list entry and nothing else. The delete mode is
/// fixed here; no tool argument reaches it.
pub fn remove_payload(id: u64) -> Value {
    json!({"download_id": id, "delete_file": false, "delete_mode": "none"})
}

fn remove_downloads(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    let a = Args::new(args, &["ids"])?;
    let ids = a
        .ids("ids", MAX_IDS)?
        .ok_or_else(|| Error::invalid("ids is required"))?;
    per_id(&ids, |id| {
        // The daemon deletes the partial data of a download that is not
        // finished when it removes the entry, so only finished ones go.
        let status = detail(daemon, id)?.status;
        if !is_finished(&status) {
            return Err(Error::Refused(
                "not removed: the download is unfinished; cancel it in PDM first".to_string(),
            ));
        }
        let r = daemon.call("remove_download", remove_payload(id))?;
        Ok(r["status"].clone())
    })
}

fn is_finished(status: &str) -> bool {
    matches!(status, "completed" | "cancelled")
}

fn get_statistics(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    Args::new(args, &[])?;
    let snap = daemon.call("get_app_snapshot", json!({}))?;
    let list = snap["downloads"].as_array().cloned().unwrap_or_default();
    let count = |status: &str| list.iter().filter(|d| d["status"] == status).count();
    let bytes: i64 = list
        .iter()
        .filter_map(|d| d["downloaded_bytes"].as_i64())
        .sum();
    let limit = snap["speed_limit"]["bytes_per_second"]
        .as_u64()
        .unwrap_or(0);
    Ok(json!({
        "downloads": {
            "total": list.len(),
            "queued": count("queued"),
            "downloading": count("downloading"),
            "paused": count("paused"),
            "completed": count("completed"),
            "failed": count("failed"),
            "cancelled": count("cancelled"),
        },
        "bytes_downloaded_total": bytes,
        "queue_running": snap["queue_control_status"]["queue_suspended"] == false,
        "max_concurrent_downloads": snap["queue_status"]["max_concurrent_downloads"],
        "speed_limit_mbps": (limit > 0).then(|| limit as f64 / 1_000_000.0),
    }))
}

fn list_queues(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    Args::new(args, &[])?;
    let control = daemon.call("get_queue_control_status", json!({}))?;
    let status = daemon.call("get_queue_status", json!({}))?;
    Ok(json!({"queues": [{
        "name": "main",
        "running": control["queue_suspended"] == false,
        "active": control["active_downloads"],
        "waiting": control["queued_downloads"],
        "paused": control["paused_downloads"],
        "max_concurrent": status["max_concurrent_downloads"],
        "free_slots": status["available_slots"],
    }]}))
}

fn set_queue(daemon: &Daemon, args: Option<&Value>, run: bool) -> Result<Value> {
    Args::new(args, &[])?;
    let reply = daemon.call(
        if run { "resume_queue" } else { "suspend_queue" },
        json!({}),
    )?;
    Ok(json!({"running": reply["queue_suspended"] == false}))
}

fn set_speed_limit(daemon: &Daemon, args: Option<&Value>) -> Result<Value> {
    let a = Args::new(args, &["mbps"])?;
    let mbps = a
        .number("mbps", 0.0, 10_000.0)?
        .ok_or_else(|| Error::invalid("mbps is required"))?;
    let bytes = (mbps * 1_000_000.0).round() as i64;
    let reply = daemon.call("set_speed_limit", json!({"bytes_per_second": bytes}))?;
    let now = reply["bytes_per_second"].as_u64().unwrap_or(0);
    Ok(json!({
        "unlimited": now == 0,
        "limit_mbps": (now > 0).then(|| now as f64 / 1_000_000.0),
    }))
}

fn show_pdm(cfg: &Config, args: Option<&Value>) -> Result<Value> {
    Args::new(args, &[])?;
    launch::start_ui(&cfg.app_dir, false)?;
    Ok(json!({"status": "requested"}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daemon_error(code: &str, message: &str) -> Error {
        Error::Daemon {
            code: code.into(),
            message: message.into(),
        }
    }

    #[test]
    fn only_the_refusal_of_the_mcp_source_leads_to_a_fallback() {
        let old = daemon_error(
            "INVALID_REQUEST",
            "invalid add_download payload: unknown variant `mcp`, expected one of `chrome`, `edge`, `firefox`",
        );
        assert!(is_unknown_source(&old));

        for other in [
            daemon_error(
                "INVALID_REQUEST",
                "invalid add_download payload: missing field `url`",
            ),
            daemon_error("INVALID_REQUEST", "unknown variant `other`"),
            daemon_error("INVALID_REQUEST", ""),
            daemon_error("DAEMON_BUSY", "unknown variant `mcp`"),
            daemon_error("INTERNAL", "unknown variant `mcp`"),
            Error::unavailable("unknown variant `mcp`"),
        ] {
            assert!(!is_unknown_source(&other));
        }
    }

    #[test]
    fn remove_never_asks_for_a_file_to_be_deleted() {
        let p = remove_payload(7);
        assert_eq!(p["download_id"], 7);
        assert_eq!(p["delete_file"], false);
        assert_eq!(p["delete_mode"], "none");
        assert_eq!(p.as_object().unwrap().len(), 3);
    }

    #[test]
    fn percent_rounds_to_one_decimal_and_handles_unknown_totals() {
        assert_eq!(percent(1, Some(3)), json!(33.3));
        assert_eq!(percent(5, Some(5)), json!(100.0));
        assert_eq!(percent(9, Some(5)), json!(100.0));
        assert_eq!(percent(5, None), Value::Null);
        assert_eq!(percent(5, Some(0)), Value::Null);
        assert_eq!(percent(-5, Some(10)), json!(0.0));
    }

    #[test]
    fn a_whole_add_call_fits_in_the_time_clients_allow() {
        // Clients cut a call at 60 seconds. The two waits together must stay
        // clearly below that, and the answer must keep a real share.
        assert!(CALL_BUDGET <= Duration::from_secs(50));
        assert!(PENDING_WAIT <= Duration::from_secs(20));
        assert!(CALL_BUDGET >= PENDING_WAIT + Duration::from_secs(20));
    }

    #[test]
    fn a_wait_without_a_time_lasts_45_seconds() {
        assert_eq!(DEFAULT_WAIT_SECONDS, 45);
    }

    #[test]
    fn only_the_four_resting_states_end_a_wait() {
        for s in ["completed", "failed", "cancelled", "paused"] {
            assert!(is_settled(s));
        }
        for s in ["queued", "downloading", "weird"] {
            assert!(!is_settled(s));
        }
    }

    #[test]
    fn events_end_a_wait_only_for_the_same_download() {
        let done = json!({"type": "download_completed", "payload": {"download_id": 4}});
        assert!(ends_download(&done, 4));
        assert!(!ends_download(&done, 5));
        let progress = json!({"type": "download_progress", "payload": {"download_id": 4}});
        assert!(!ends_download(&progress, 4));
    }

    #[test]
    fn eta_comes_from_remaining_bytes_and_speed() {
        let d = Detail {
            id: 1,
            filename: "a".into(),
            status: "downloading".into(),
            downloaded_bytes: 400,
            total_size: Some(1000),
            download_kind: String::new(),
        };
        let out = describe(&d, Some(100));
        assert_eq!(out["eta_seconds"], 6);
        assert_eq!(out["percent"], 40.0);
        assert_eq!(describe(&d, None)["eta_seconds"], Value::Null);
        assert_eq!(describe(&d, Some(0))["eta_seconds"], Value::Null);
    }
}
