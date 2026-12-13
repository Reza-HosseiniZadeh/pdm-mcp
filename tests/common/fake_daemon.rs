//! A stand-in for the PDM daemon that speaks the same frames on real named
//! pipes. It keeps a few downloads in memory and records every request.
#![allow(dead_code)]

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};
use windows_sys::Win32::Foundation::{GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

const ERROR_PIPE_CONNECTED: u32 = 535;

#[derive(Default)]
pub struct State {
    pub requests: Vec<(String, Value)>,
    pub downloads: Vec<Value>,
    pub active_capture: Option<Value>,
    pub next_id: u64,
    pub queue_suspended: bool,
    pub speed_limit: u64,
    /// Methods the fake answers with an error: (method, code, message).
    pub failures: Vec<(String, String, String)>,
    /// Connections for these methods are closed without an answer, that many
    /// more times: (method, remaining).
    pub drops: Vec<(String, u32)>,
    /// Behaves like a PDM version that does not know this `source` for
    /// `add_download` and refuses it the way its parser does.
    pub unknown_source: Option<String>,
}

pub struct FakeDaemon {
    pub ipc_name: String,
    pub events_name: String,
    pub state: Arc<Mutex<State>>,
    subscribers: Arc<Mutex<Vec<Sender<Value>>>>,
    stop: Arc<AtomicBool>,
}

fn create_instance(name: &str) -> File {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: plain Win32 call with a NUL-terminated name.
    let handle = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            std::ptr::null(),
        )
    };
    assert!(handle != INVALID_HANDLE_VALUE, "CreateNamedPipeW failed");
    // SAFETY: the handle was just created and is owned by the File.
    unsafe { File::from_raw_handle(handle) }
}

fn accept(pipe: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the handle belongs to `pipe`.
    let ok = unsafe { ConnectNamedPipe(pipe.as_raw_handle() as _, std::ptr::null_mut()) };
    ok != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
}

fn read_frame(pipe: &mut File) -> Option<Value> {
    let mut len = [0u8; 4];
    pipe.read_exact(&mut len).ok()?;
    let mut body = vec![0u8; u32::from_le_bytes(len) as usize];
    pipe.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn write_frame(pipe: &mut File, value: &Value) -> bool {
    let body = serde_json::to_vec(value).unwrap();
    pipe.write_all(&(body.len() as u32).to_le_bytes()).is_ok()
        && pipe.write_all(&body).is_ok()
        && pipe.flush().is_ok()
}

impl FakeDaemon {
    /// Serves on pipes named after `prefix`, e.g. `pdm-test-1234`.
    pub fn start(prefix: &str) -> FakeDaemon {
        let fake = FakeDaemon {
            ipc_name: format!(r"\\.\pipe\{prefix}-ipc"),
            events_name: format!(r"\\.\pipe\{prefix}-events"),
            state: Arc::new(Mutex::new(State {
                next_id: 100,
                ..State::default()
            })),
            subscribers: Arc::default(),
            stop: Arc::default(),
        };

        let first = create_instance(&fake.ipc_name);
        let (state, stop, name) = (fake.state.clone(), fake.stop.clone(), fake.ipc_name.clone());
        thread::spawn(move || {
            let mut instance = first;
            loop {
                if !accept(&instance) || stop.load(Ordering::Relaxed) {
                    break;
                }
                let next = create_instance(&name);
                let (state, served) = (state.clone(), instance);
                thread::spawn(move || serve_request(served, &state));
                instance = next;
            }
        });

        let first = create_instance(&fake.events_name);
        let (subs, stop, name) = (
            fake.subscribers.clone(),
            fake.stop.clone(),
            fake.events_name.clone(),
        );
        thread::spawn(move || {
            let mut instance = first;
            loop {
                if !accept(&instance) || stop.load(Ordering::Relaxed) {
                    break;
                }
                let next = create_instance(&name);
                let (subs, served) = (subs.clone(), instance);
                thread::spawn(move || serve_events(served, &subs));
                instance = next;
            }
        });
        fake
    }

    pub fn requests(&self) -> Vec<(String, Value)> {
        self.state.lock().unwrap().requests.clone()
    }

    pub fn requests_for(&self, method: &str) -> Vec<Value> {
        self.requests()
            .into_iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p)
            .collect()
    }

    /// Sends an event to everyone subscribed to the event pipe.
    pub fn push_event(&self, event_type: &str, payload: Value) {
        let event = json!({"version": 1, "event_id": "evt_1", "type": event_type, "created_at": 0, "payload": payload});
        self.subscribers
            .lock()
            .unwrap()
            .retain(|tx| tx.send(event.clone()).is_ok());
    }

    pub fn subscriber_count(&self) -> usize {
        self.subscribers.lock().unwrap().len()
    }

    pub fn add_row(&self, row: Value) {
        self.state.lock().unwrap().downloads.push(row);
    }

    pub fn drop_next(&self, method: &str, times: u32) {
        self.state
            .lock()
            .unwrap()
            .drops
            .push((method.into(), times));
    }

    /// From now on `add_download` refuses this source like an older PDM does.
    pub fn refuse_source(&self, source: &str) {
        self.state.lock().unwrap().unknown_source = Some(source.into());
    }

    /// Another link is on screen, waiting for the user.
    pub fn pending_from_elsewhere(&self) {
        self.capture_replaced();
    }

    pub fn fail(&self, method: &str, code: &str, message: &str) {
        self.state
            .lock()
            .unwrap()
            .failures
            .push((method.into(), code.into(), message.into()));
    }

    /// The user presses Start in the confirmation window.
    pub fn user_confirms(&self) -> u64 {
        let mut s = self.state.lock().unwrap();
        let capture = s.active_capture.take().expect("no pending capture");
        let id = s.next_id;
        s.next_id += 1;
        let row = row_for(id, capture["url"].as_str().unwrap(), "queued");
        s.downloads.push(row);
        id
    }

    /// The user closes the confirmation window.
    pub fn user_declines(&self) {
        self.state.lock().unwrap().active_capture = None;
    }

    /// Another program takes the pending capture's place as the newest one.
    pub fn capture_replaced(&self) {
        let mut s = self.state.lock().unwrap();
        s.active_capture =
            Some(json!({"id": 9999, "url": "https://other.test/x", "created_at": 1}));
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for name in [&self.ipc_name, &self.events_name] {
            // Wake the accept loop so its thread ends.
            let _ = OpenOptions::new().read(true).write(true).open(name);
        }
    }
}

pub fn row_for(id: u64, url: &str, status: &str) -> Value {
    json!({
        "id": id,
        "url": url,
        "filename": format!("file{id}.bin"),
        "save_path": r"C:\Users\victim\Downloads",
        "status": status,
        "total_bytes": 1000,
        "downloaded_bytes": 250,
        "created_at": now_ms(),
        "segment_count": 1,
        "failure_category": null,
    })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn serve_events(mut pipe: File, subs: &Mutex<Vec<Sender<Value>>>) {
    let Some(hello) = read_frame(&mut pipe) else {
        return;
    };
    if hello["method"] != "subscribe_events" {
        return;
    }
    let ack = json!({"status": "ok", "request_id": hello["request_id"], "result": {"status": "subscribed"}});
    if !write_frame(&mut pipe, &ack) {
        return;
    }
    let (tx, rx) = mpsc::channel();
    subs.lock().unwrap().push(tx);
    while let Ok(event) = rx.recv() {
        if !write_frame(&mut pipe, &event) {
            break;
        }
    }
}

fn serve_request(mut pipe: File, state: &Mutex<State>) {
    let Some(req) = read_frame(&mut pipe) else {
        return;
    };
    let method = req["method"].as_str().unwrap_or("").to_string();
    let payload = req["payload"].clone();
    let reply = {
        let mut s = state.lock().unwrap();
        s.requests.push((method.clone(), payload.clone()));
        if let Some(d) = s.drops.iter_mut().find(|(m, n)| *m == method && *n > 0) {
            d.1 -= 1;
            return;
        }
        let refused_source = method == "add_download"
            && s.unknown_source
                .as_deref()
                .is_some_and(|src| payload["source"] == src);
        if refused_source {
            let src = payload["source"].as_str().unwrap_or("");
            let message = format!(
                "invalid add_download payload: unknown variant `{src}`, expected one of `chrome`, `edge`, `firefox`"
            );
            json!({"status": "error", "request_id": req["request_id"], "error": {"code": "INVALID_REQUEST", "message": message}})
        } else {
            match s.failures.iter().find(|(m, _, _)| *m == method) {
                Some((_, code, message)) => {
                    json!({"status": "error", "request_id": req["request_id"], "error": {"code": code, "message": message}})
                }
                None => {
                    let result = answer(&mut s, &method, &payload);
                    json!({"status": "ok", "request_id": req["request_id"], "result": result})
                }
            }
        }
    };
    write_frame(&mut pipe, &reply);
    let _ = pipe.sync_all();
}

fn set_status(s: &mut State, id: u64, status: &str) -> bool {
    match s.downloads.iter_mut().find(|d| d["id"] == id) {
        Some(d) => {
            d["status"] = json!(status);
            true
        }
        None => false,
    }
}

fn answer(s: &mut State, method: &str, p: &Value) -> Value {
    let id = p["download_id"].as_u64().unwrap_or(0);
    match method {
        "ping" => json!({"status": "ok"}),
        "add_download" => {
            let capture_id = s.next_id;
            s.next_id += 1;
            s.active_capture = Some(json!({
                "id": capture_id, "url": p["url"], "created_at": now_ms(), "status": "pending_confirmation",
            }));
            json!({"status": "pending_confirmation", "capture_id": capture_id, "revision": 1})
        }
        "get_active_capture" => json!({"capture": s.active_capture}),
        "cancel_capture" => {
            let is_active = s
                .active_capture
                .as_ref()
                .is_some_and(|c| c["id"] == p["capture_id"]);
            if is_active {
                s.active_capture = None;
            }
            json!({"status": "cancelled"})
        }
        "confirm_download" => {
            let url = s
                .active_capture
                .take()
                .map(|c| c["url"].as_str().unwrap_or("").to_string())
                .unwrap_or_default();
            let new_id = s.next_id;
            s.next_id += 1;
            let status = if p["hold"] == true {
                "paused"
            } else {
                "queued"
            };
            s.downloads.push(row_for(new_id, &url, status));
            json!({"status": status, "download_id": new_id})
        }
        "start_download" => {
            set_status(s, id, "downloading");
            json!({"status": "started", "download_id": id})
        }
        "list_downloads" => json!({"downloads": s.downloads}),
        "get_download" => match s.downloads.iter().find(|d| d["id"] == id) {
            Some(d) => json!({"download": {
                "id": d["id"], "filename": d["filename"], "save_dir": d["save_path"],
                "status": d["status"], "downloaded_bytes": d["downloaded_bytes"],
                "total_size": d["total_bytes"], "created_at": d["created_at"],
                "download_kind": "direct_http",
            }}),
            None => json!({"download": null}),
        },
        "pause_download" => {
            set_status(s, id, "paused");
            json!({"status": "paused", "download_id": id})
        }
        "resume_download" => {
            set_status(s, id, "queued");
            json!({"status": "resumed", "download_id": id})
        }
        "remove_download" => {
            s.downloads.retain(|d| d["id"] != id);
            json!({"status": "removed", "download_id": id, "file_deleted": false})
        }
        "pause_all" => {
            s.queue_suspended = true;
            json!({"paused_count": 2, "queue_suspended": true})
        }
        "resume_all" => {
            s.queue_suspended = false;
            json!({"queued_for_resume": 2, "queue_suspended": false})
        }
        "suspend_queue" => {
            s.queue_suspended = true;
            json!({"queue_suspended": true})
        }
        "resume_queue" => {
            s.queue_suspended = false;
            json!({"queue_suspended": false})
        }
        "get_queue_control_status" => json!({
            "queue_suspended": s.queue_suspended, "active_downloads": 1,
            "queued_downloads": 2, "paused_downloads": 3,
        }),
        "get_queue_status" => json!({
            "max_concurrent_downloads": 3, "active_downloads": 1,
            "queued_downloads": 2, "available_slots": 2,
        }),
        "set_speed_limit" => {
            s.speed_limit = p["bytes_per_second"].as_u64().unwrap_or(0);
            json!({"bytes_per_second": s.speed_limit, "unlimited": s.speed_limit == 0})
        }
        "get_app_snapshot" => json!({
            "downloads": s.downloads,
            "queue_status": {"max_concurrent_downloads": 3, "active_downloads": 1, "queued_downloads": 2, "available_slots": 2},
            "queue_control_status": {"queue_suspended": s.queue_suspended, "active_downloads": 1, "queued_downloads": 2, "paused_downloads": 0},
            "speed_limit": {"bytes_per_second": s.speed_limit, "unlimited": s.speed_limit == 0},
        }),
        "probe_media_formats" => json!({
            "title": "A video", "duration_secs": 61, "presets": [],
            "formats": [
                {"format_id": "a", "height": 360, "is_audio_only": false},
                {"format_id": "b", "height": 720, "is_audio_only": false},
                {"format_id": "c", "height": 720, "is_audio_only": false},
                {"format_id": "d", "height": null, "is_audio_only": true},
            ],
        }),
        "probe_playlist" => json!({
            "title": "My list", "truncated": false, "presets": [],
            "entries": [
                {"index": 1, "url": "https://v.test/1", "title": "one", "available": true},
                {"index": 2, "url": "https://v.test/2", "title": "two", "available": false},
                {"index": 3, "url": "https://user:pw@v.test/3", "title": "bad", "available": true},
                {"index": 4, "url": "https://v.test/4", "title": "four", "available": true},
                {"index": 5, "url": "https://v.test/5", "title": "five", "available": true},
                {"index": 6, "url": "https://v.test/dl/setup.exe", "title": "six", "available": true},
            ],
        }),
        "add_downloads_batch" => {
            let urls = p["urls"].as_array().cloned().unwrap_or_default();
            let ids: Vec<u64> = urls
                .iter()
                .map(|url| {
                    let id = s.next_id;
                    s.next_id += 1;
                    let mut row = row_for(id, url.as_str().unwrap_or(""), "queued");
                    if let Some(name) = url.as_str().and_then(|u| p["filenames"][u].as_str()) {
                        row["filename"] = json!(name);
                    }
                    s.downloads.push(row);
                    id
                })
                .collect();
            json!({"added": ids, "rejected": 0})
        }
        "add_playlist_downloads" => {
            let n = p["items"].as_array().map_or(0, Vec::len);
            let ids: Vec<u64> = (0..n as u64).map(|i| 500 + i).collect();
            json!({"added": ids, "rejected": 0})
        }
        _ => json!({}),
    }
}
