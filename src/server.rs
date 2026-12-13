//! The MCP session: reads requests line by line, answers them, and keeps the
//! protocol on stdout clean.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use serde_json::{json, Value};

use crate::config::Config;
use crate::handlers::{Handlers, Interrupt};
use crate::log::Log;
use crate::rpc::{self, Incoming};
use crate::tools;

/// Longest input line accepted.
pub const MAX_LINE: usize = 1024 * 1024;

const INSTRUCTIONS: &str = "Persian Download Manager (PDM) is the user's download manager on this \
    computer. When the user asks to download a file, video, audio or link, use add_download, \
    even if they do not mention PDM, unless they name another tool or a folder it must go to. \
    Do not use it for things you fetch for your own work, such as packages, repositories, API \
    calls or pages you read. The user confirms new links in the PDM window unless they turned \
    on auto-confirm.";

enum Input {
    Line(String),
    TooLong,
    Eof,
}

/// Lines from stdin, read on their own thread so that a long wait can still
/// notice a cancellation or a closed connection.
struct Inbox {
    rx: Receiver<Input>,
    pending: VecDeque<Input>,
    closed: bool,
    /// The id of the request being answered.
    serving: Option<Value>,
}

impl Inbox {
    fn spawn<R: Read + Send + 'static>(input: R) -> Inbox {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || read_lines(input, tx));
        Inbox {
            rx,
            pending: VecDeque::new(),
            closed: false,
            serving: None,
        }
    }

    fn next(&mut self) -> Input {
        self.pending
            .pop_front()
            .unwrap_or_else(|| self.rx.recv().unwrap_or(Input::Eof))
    }
}

impl Interrupt for Inbox {
    /// True when the client cancelled the request in progress or closed the
    /// connection. A cancellation of any other request is ignored. Other
    /// messages that arrive meanwhile are kept in order.
    fn interrupted(&mut self) -> bool {
        if self.closed {
            return true;
        }
        loop {
            match self.rx.try_recv() {
                Ok(Input::Line(line)) if cancels(&line, self.serving.as_ref()) => return true,
                Ok(Input::Eof) | Err(TryRecvError::Disconnected) => {
                    self.closed = true;
                    self.pending.push_back(Input::Eof);
                    return true;
                }
                Ok(other) => self.pending.push_back(other),
                Err(TryRecvError::Empty) => return false,
            }
        }
    }

    fn serving(&mut self, request: Option<&Value>) {
        self.serving = request.cloned();
    }
}

/// True when `line` is a cancellation of the request with id `serving`.
fn cancels(line: &str, serving: Option<&Value>) -> bool {
    let Some(serving) = serving else {
        return false;
    };
    match rpc::parse(line) {
        Incoming::Notification { method, params } if method == "notifications/cancelled" => {
            params.as_ref().and_then(|p| p.get("requestId")) == Some(serving)
        }
        _ => false,
    }
}

fn read_lines<R: Read>(input: R, tx: Sender<Input>) {
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let chunk = match reader.fill_buf() {
            Ok(chunk) if !chunk.is_empty() => chunk,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            _ => break,
        };
        let end = chunk.iter().position(|&b| b == b'\n');
        let take = end.unwrap_or(chunk.len());
        if !too_long {
            line.extend_from_slice(&chunk[..take]);
            too_long = line.len() > MAX_LINE;
        }
        reader.consume(end.map_or(take, |i| i + 1));
        if too_long {
            // Keep nothing of an oversized line; just skip to its end.
            line.clear();
        }
        if end.is_some() {
            let message = if too_long {
                Some(Input::TooLong)
            } else {
                let text = String::from_utf8_lossy(&line).trim().to_string();
                (!text.is_empty()).then_some(Input::Line(text))
            };
            too_long = false;
            line.clear();
            if message.is_some_and(|m| tx.send(m).is_err()) {
                return;
            }
        }
    }
    let _ = tx.send(Input::Eof);
}

pub struct Server {
    cfg: Config,
    handlers: Handlers,
    log: Log,
    initialized: bool,
}

impl Server {
    pub fn new(cfg: Config) -> Server {
        let log = cfg.log_path.clone().map_or_else(Log::disabled, Log::new);
        Server {
            cfg,
            handlers: Handlers::new(),
            log,
            initialized: false,
        }
    }

    /// Answers one line. `None` means nothing is to be sent back.
    pub fn handle_line(&mut self, line: &str, intr: &mut dyn Interrupt) -> Option<String> {
        match rpc::parse(line) {
            Incoming::Invalid { id, code, reason } => Some(rpc::error(&id, code, reason)),
            Incoming::Notification { .. } | Incoming::Response => None,
            Incoming::Request { id, method, params } => {
                self.request(&id, &method, params.as_ref(), intr)
            }
        }
    }

    fn request(
        &mut self,
        id: &Value,
        method: &str,
        params: Option<&Value>,
        intr: &mut dyn Interrupt,
    ) -> Option<String> {
        if method == "ping" {
            return Some(rpc::result(id, json!({})));
        }
        if method == "initialize" {
            return Some(self.initialize(id, params));
        }
        if !self.initialized {
            return Some(rpc::error(
                id,
                rpc::INVALID_REQUEST,
                "initialize has not been called",
            ));
        }
        match method {
            "tools/list" => Some(rpc::result(id, json!({"tools": tools::definitions()}))),
            "tools/call" => self.call_tool(id, params, intr),
            _ => Some(rpc::error(id, rpc::METHOD_NOT_FOUND, "method not found")),
        }
    }

    fn initialize(&mut self, id: &Value, params: Option<&Value>) -> String {
        let Some(requested) = params
            .and_then(|p| p.get("protocolVersion"))
            .and_then(Value::as_str)
        else {
            return rpc::error(id, rpc::INVALID_PARAMS, "protocolVersion is required");
        };
        self.initialized = true;
        rpc::result(
            id,
            json!({
                "protocolVersion": rpc::negotiate(Some(requested)),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {
                    "name": "pdm-mcp",
                    "title": "Persian Download Manager",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": INSTRUCTIONS,
            }),
        )
    }

    fn call_tool(
        &mut self,
        id: &Value,
        params: Option<&Value>,
        intr: &mut dyn Interrupt,
    ) -> Option<String> {
        let Some(name) = params.and_then(|p| p.get("name")).and_then(Value::as_str) else {
            return Some(rpc::error(id, rpc::INVALID_PARAMS, "tool name is required"));
        };
        let Some(tool) = tools::find(name) else {
            return Some(rpc::error(id, rpc::INVALID_PARAMS, "unknown tool"));
        };
        let arguments = params.and_then(|p| p.get("arguments"));

        intr.serving(Some(id));
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            self.handlers.call(&self.cfg, intr, tool.name, arguments)
        }));
        intr.serving(None);
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(_) => {
                self.log.record(tool.name, "panic");
                return Some(rpc::error(id, rpc::INTERNAL_ERROR, "internal error"));
            }
        };
        match outcome {
            Ok(value) => {
                self.log.record(tool.name, "ok");
                Some(rpc::result(id, tool_result(&value.to_string(), false)))
            }
            // A cancelled request gets no answer.
            Err(e) if e.code() == "cancelled" => {
                self.log.record(tool.name, "cancelled");
                None
            }
            Err(e) => {
                self.log.record(tool.name, e.code());
                Some(rpc::result(id, tool_result(&e.to_string(), true)))
            }
        }
    }
}

fn tool_result(text: &str, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// Serves one MCP session until the input closes.
pub fn run<R, W>(cfg: Config, input: R, mut output: W) -> io::Result<()>
where
    R: Read + Send + 'static,
    W: Write,
{
    let mut inbox = Inbox::spawn(input);
    let mut server = Server::new(cfg);
    loop {
        let reply = match inbox.next() {
            Input::Eof => return Ok(()),
            Input::TooLong => Some(rpc::error(
                &Value::Null,
                rpc::INVALID_REQUEST,
                "message is longer than 1 MiB",
            )),
            Input::Line(line) => server.handle_line(&line, &mut inbox),
        };
        if let Some(reply) = reply {
            output.write_all(reply.as_bytes())?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn lines(data: &[u8]) -> Vec<String> {
        let (tx, rx) = mpsc::channel();
        read_lines(Cursor::new(data.to_vec()), tx);
        rx.iter()
            .map(|i| match i {
                Input::Line(l) => l,
                Input::TooLong => "<too long>".into(),
                Input::Eof => "<eof>".into(),
            })
            .collect()
    }

    #[test]
    fn splits_lines_trims_and_skips_blanks() {
        assert_eq!(
            lines(b"one\r\n\n  two \nthree"),
            ["one", "two", "<eof>"].map(String::from)
        );
        // A last line without a newline is dropped: the client never finished it.
        assert_eq!(lines(b""), ["<eof>"].map(String::from));
    }

    #[test]
    fn an_oversized_line_is_reported_once_and_the_next_line_still_works() {
        let mut data = vec![b'x'; MAX_LINE + 10];
        data.extend_from_slice(b"\nok\n");
        assert_eq!(
            lines(&data),
            ["<too long>", "ok", "<eof>"].map(String::from)
        );

        let mut exact = vec![b'y'; MAX_LINE];
        exact.extend_from_slice(b"\n");
        let out = lines(&exact);
        assert_eq!(out[0].len(), MAX_LINE);
    }

    #[test]
    fn a_cancellation_counts_only_for_the_request_it_names() {
        let cancel = |id: &str| {
            format!(
                r#"{{"jsonrpc":"2.0","method":"notifications/cancelled","params":{{"requestId":{id}}}}}"#
            )
        };
        let serving = json!(7);
        assert!(cancels(&cancel("7"), Some(&serving)));
        assert!(!cancels(&cancel("6"), Some(&serving)));
        assert!(!cancels(&cancel("\"7\""), Some(&serving)));
        assert!(cancels(&cancel("\"a\""), Some(&json!("a"))));
        // Nothing is being served, so there is nothing to cancel.
        assert!(!cancels(&cancel("7"), None));
    }

    #[test]
    fn only_a_notification_with_the_right_shape_cancels() {
        let serving = json!(1);
        assert!(!cancels(
            r#"{"jsonrpc":"2.0","id":1,"method":"notifications/cancelled","params":{"requestId":1}}"#,
            Some(&serving)
        ));
        assert!(!cancels(
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#,
            Some(&serving)
        ));
        assert!(!cancels(
            r#"{"jsonrpc":"2.0","method":"ping","params":{"requestId":1}}"#,
            Some(&serving)
        ));
        assert!(!cancels("garbage", Some(&serving)));
    }
}
