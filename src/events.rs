//! The daemon's event pipe. It pushes small JSON events (progress, completed,
//! failed, ...) to anyone who subscribes.

use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{json, Value};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::IO::CancelIoEx;

use crate::config::Config;
use crate::error::{Error, Result};
use crate::pipe;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub enum Next {
    Event(Value),
    Idle,
    Closed,
}

pub struct EventStream {
    file: Arc<File>,
    events: Receiver<Value>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl EventStream {
    /// Connects to the event pipe (after checking who serves it) and
    /// subscribes. Fails when the daemon is not running.
    pub fn open(cfg: &Config) -> Result<EventStream> {
        let file = pipe::connect(&cfg.events_pipe, &*cfg.check)?
            .ok_or_else(|| Error::unavailable("the PDM event pipe is not available"))?;

        let hello = serde_json::to_vec(&json!({
            "protocol_version": 1,
            "request_id": 1,
            "method": "subscribe_events",
            "payload": {},
        }))
        .map_err(|e| Error::unavailable(e.to_string()))?;
        let ack = pipe::with_deadline(&file, HANDSHAKE_TIMEOUT, |mut f| {
            pipe::write_frame(&mut f, &hello)?;
            pipe::read_frame(&mut f)
        })?;
        let ack: Value = serde_json::from_slice(&ack).unwrap_or(Value::Null);
        if ack["status"] != "ok" {
            return Err(Error::unavailable("PDM refused the event subscription"));
        }

        let file = Arc::new(file);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let reader = {
            let (file, stop) = (Arc::clone(&file), Arc::clone(&stop));
            thread::spawn(move || {
                let mut pipe_end = &*file;
                while !stop.load(Ordering::Relaxed) {
                    let Ok(frame) = pipe::read_frame(&mut pipe_end) else {
                        break;
                    };
                    let Ok(event) = serde_json::from_slice::<Value>(&frame) else {
                        continue;
                    };
                    if tx.send(event).is_err() {
                        break;
                    }
                }
            })
        };
        Ok(EventStream {
            file,
            events,
            stop,
            reader: Some(reader),
        })
    }

    pub fn next(&self, wait: Duration) -> Next {
        match self.events.recv_timeout(wait) {
            Ok(event) => Next::Event(event),
            Err(RecvTimeoutError::Timeout) => Next::Idle,
            Err(RecvTimeoutError::Disconnected) => Next::Closed,
        }
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let handle = self.file.as_raw_handle() as HANDLE;
        if let Some(reader) = self.reader.take() {
            // The reader sits in a blocking read; cancel until it notices.
            while !reader.is_finished() {
                // SAFETY: `self.file` keeps the handle open.
                unsafe { CancelIoEx(handle, std::ptr::null()) };
                thread::sleep(Duration::from_millis(5));
            }
            let _ = reader.join();
        }
    }
}
