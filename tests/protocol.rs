//! The JSON-RPC layer as a client sees it: lines in, lines out.

mod common;

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::fake_daemon::row_for;
use common::{NeverInterrupted, Rig};
use pdm_mcp::server::{self, Server};
use serde_json::{json, Value};

fn talk(server: &mut Server, line: &str) -> Option<Value> {
    server
        .handle_line(line, &mut NeverInterrupted)
        .map(|s| serde_json::from_str(&s).unwrap())
}

fn initialized(rig: &Rig) -> Server {
    let mut s = Server::new(rig.cfg_clone());
    talk(&mut s, r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#).unwrap();
    s
}

#[test]
fn initialize_negotiates_and_describes_the_server() {
    let rig = Rig::new(true);
    let mut s = Server::new(rig.cfg_clone());
    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#).unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(r["result"]["serverInfo"]["name"], "pdm-mcp");
    assert_eq!(r["result"]["capabilities"]["tools"]["listChanged"], false);
    assert!(r["result"]["capabilities"].get("resources").is_none());

    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#).unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");

    let r = talk(
        &mut s,
        r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{}}"#,
    )
    .unwrap();
    assert_eq!(r["error"]["code"], -32602);
}

#[test]
fn the_instructions_tell_a_client_when_to_use_pdm() {
    let rig = Rig::new(true);
    let mut s = Server::new(rig.cfg_clone());
    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).unwrap();
    let text = r["result"]["instructions"].as_str().unwrap();
    // Some clients read only the start of the text.
    assert!(text.is_ascii() && text.len() <= 512, "{} bytes", text.len());
    assert!(text.contains("add_download"));
    assert!(text.contains("even if they do not mention PDM"));
    assert!(text.contains("Do not use it for things you fetch for your own work"));
}

#[test]
fn tools_need_initialize_first_but_ping_does_not() {
    let rig = Rig::new(true);
    let mut s = Server::new(rig.cfg_clone());
    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    assert_eq!(r["error"]["code"], -32600);
    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#).unwrap();
    assert_eq!(r["result"], json!({}));
}

#[test]
fn tools_list_has_fifteen_tools_even_when_the_switch_is_off() {
    let rig = Rig::new(true);
    rig.set_gate(false, false);
    let mut s = initialized(&rig);
    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    assert_eq!(r["result"]["tools"].as_array().unwrap().len(), 15);
}

#[test]
fn unknown_methods_and_tools_are_protocol_errors() {
    let rig = Rig::new(true);
    let mut s = initialized(&rig);
    let r = talk(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#,
    )
    .unwrap();
    assert_eq!(r["error"]["code"], -32601);
    let r = talk(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"open_file","arguments":{}}}"#).unwrap();
    assert_eq!(r["error"]["code"], -32602);
    let r = talk(
        &mut s,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{}}"#,
    )
    .unwrap();
    assert_eq!(r["error"]["code"], -32602);
}

#[test]
fn notifications_and_stray_responses_get_no_reply() {
    let rig = Rig::new(true);
    let mut s = initialized(&rig);
    assert!(talk(
        &mut s,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
    )
    .is_none());
    assert!(talk(&mut s, r#"{"jsonrpc":"2.0","id":9,"result":{}}"#).is_none());
}

#[test]
fn garbage_and_batches_get_an_error_with_a_null_id() {
    let rig = Rig::new(true);
    let mut s = initialized(&rig);
    for line in [
        "{nope",
        "[]",
        r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#,
        "7",
    ] {
        let r = talk(&mut s, line).unwrap();
        assert!(r["error"]["code"].as_i64().unwrap() < 0, "{line}");
        assert_eq!(r["id"], Value::Null);
    }
}

#[test]
fn tool_results_are_text_content_and_errors_set_is_error() {
    let rig = Rig::new(true);
    let mut s = initialized(&rig);
    let ok = talk(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_statistics","arguments":{}}}"#).unwrap();
    assert_eq!(ok["result"]["isError"], false);
    assert_eq!(ok["result"]["content"][0]["type"], "text");
    let body: Value =
        serde_json::from_str(ok["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(body["downloads"].is_object());

    let bad = talk(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_download","arguments":{"id":"x"}}}"#).unwrap();
    assert_eq!(bad["result"]["isError"], true);

    rig.set_gate(false, false);
    let off = talk(&mut s, r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_statistics","arguments":{}}}"#).unwrap();
    assert_eq!(off["result"]["isError"], true);
    assert!(off["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Settings"));
}

#[test]
fn the_audit_log_names_tools_and_outcomes_only() {
    let rig = Rig::new(true);
    let mut s = initialized(&rig);
    talk(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"add_download","arguments":{"url":"https://secret.test/Private-File.zip?token=abc","filename":"Private-File.zip"}}}"#).unwrap();
    talk(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_download","arguments":{"id":1}}}"#).unwrap();
    let log = std::fs::read_to_string(rig.dir.path("mcp.log")).unwrap();
    assert!(log.contains("add_download ok"), "{log}");
    assert!(
        !log.contains("secret") && !log.contains("Private") && !log.contains("token"),
        "{log}"
    );
}

/// Stdin of a live session: lines are fed in by the test.
struct Feed {
    rx: Receiver<Vec<u8>>,
    left: Vec<u8>,
}

impl Read for Feed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            match self.rx.recv() {
                Ok(bytes) => self.left = bytes,
                Err(_) => return Ok(0),
            }
        }
        let n = self.left.len().min(buf.len());
        buf[..n].copy_from_slice(&self.left[..n]);
        self.left.drain(..n);
        Ok(n)
    }
}

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sink {
    fn replies(&self) -> Vec<Value> {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn reply_to(&self, id: i64) -> Option<Value> {
        self.replies().into_iter().find(|r| r["id"] == id)
    }

    fn wait_for(&self, id: i64, within: Duration) -> Option<Value> {
        let end = Instant::now() + within;
        while Instant::now() < end {
            if let Some(r) = self.reply_to(id) {
                return Some(r);
            }
            thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

fn say(tx: &Sender<Vec<u8>>, line: &str) {
    tx.send(format!("{line}\n").into_bytes()).unwrap();
}

fn cancel(tx: &Sender<Vec<u8>>, request_id: i64) {
    say(
        tx,
        &json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": request_id}})
            .to_string(),
    );
}

fn call(tx: &Sender<Vec<u8>>, id: i64, name: &str, arguments: Value) {
    say(
        tx,
        &json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
            .to_string(),
    );
}

#[test]
fn a_cancellation_stops_only_the_request_it_names() {
    let rig = Rig::new(true);
    rig.fake
        .add_row(row_for(5, "https://a.test/x", "downloading"));
    let (tx, rx) = mpsc::channel();
    let sink = Sink::default();
    let session = {
        let (cfg, sink) = (rig.cfg_clone(), sink.clone());
        thread::spawn(move || {
            server::run(
                cfg,
                Feed {
                    rx,
                    left: Vec::new(),
                },
                sink,
            )
        })
    };
    say(
        &tx,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    call(&tx, 2, "get_statistics", json!({}));
    assert!(sink.wait_for(2, Duration::from_secs(5)).is_some());

    // A cancellation of the request that was answered a moment ago reaches
    // the server only after the next request has started.
    call(
        &tx,
        3,
        "wait_for_download",
        json!({"id": 5, "timeout_seconds": 2}),
    );
    thread::sleep(Duration::from_millis(600));
    cancel(&tx, 2);
    let third = sink
        .wait_for(3, Duration::from_secs(10))
        .expect("the next request must run to its end");
    let body: Value =
        serde_json::from_str(third["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["timed_out"], true);

    // A cancellation that names another request is ignored; the right one stops it.
    call(
        &tx,
        4,
        "wait_for_download",
        json!({"id": 5, "timeout_seconds": 60}),
    );
    thread::sleep(Duration::from_millis(600));
    cancel(&tx, 99);
    thread::sleep(Duration::from_millis(600));
    assert!(
        sink.reply_to(4).is_none(),
        "request 4 was cancelled by mistake"
    );
    cancel(&tx, 4);
    say(&tx, r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#);
    assert!(sink.wait_for(5, Duration::from_secs(5)).is_some());
    assert!(
        sink.reply_to(4).is_none(),
        "a cancelled request gets no reply"
    );

    drop(tx);
    session.join().unwrap().unwrap();
}
