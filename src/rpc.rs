//! JSON-RPC 2.0 framing for MCP: one JSON message per line.

use serde_json::{json, Value};

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;

/// MCP protocol revisions this server speaks, newest last.
pub const SUPPORTED_VERSIONS: [&str; 3] = ["2025-03-26", "2025-06-18", "2025-11-25"];

/// Picks the protocol revision for a session: the client's own when we speak
/// it, otherwise our newest.
pub fn negotiate(requested: Option<&str>) -> &'static str {
    requested
        .and_then(|r| SUPPORTED_VERSIONS.iter().find(|v| **v == r))
        .copied()
        .unwrap_or(SUPPORTED_VERSIONS[SUPPORTED_VERSIONS.len() - 1])
}

#[derive(Debug, PartialEq)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Option<Value>,
    },
    Notification {
        method: String,
        params: Option<Value>,
    },
    /// An answer to something we never asked; ignored.
    Response,
    /// The line could not be used. `code` and `id` are for the error reply.
    Invalid {
        id: Value,
        code: i64,
        reason: &'static str,
    },
}

pub fn parse(line: &str) -> Incoming {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return invalid(PARSE_ERROR, "invalid JSON");
    };
    let Value::Object(mut map) = value else {
        return invalid(INVALID_REQUEST, "expected a single JSON-RPC object");
    };
    if map.get("jsonrpc") != Some(&json!("2.0")) {
        return invalid(INVALID_REQUEST, "jsonrpc must be \"2.0\"");
    }
    let id = map.remove("id");
    if let Some(id) = &id {
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            return invalid(INVALID_REQUEST, "id must be a string or an integer");
        }
    }
    let Some(method) = map.remove("method") else {
        return if id.is_some() && (map.contains_key("result") || map.contains_key("error")) {
            Incoming::Response
        } else {
            Incoming::Invalid {
                id: id.unwrap_or(Value::Null),
                code: INVALID_REQUEST,
                reason: "method is missing",
            }
        };
    };
    let Value::String(method) = method else {
        return Incoming::Invalid {
            id: id.unwrap_or(Value::Null),
            code: INVALID_REQUEST,
            reason: "method must be a string",
        };
    };
    let params = map.remove("params");
    match id {
        Some(id) => Incoming::Request { id, method, params },
        None => Incoming::Notification { method, params },
    }
}

fn invalid(code: i64, reason: &'static str) -> Incoming {
    Incoming::Invalid {
        id: Value::Null,
        code,
        reason,
    }
}

pub fn result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

pub fn error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_echoes_supported_versions_and_falls_back_to_the_newest() {
        assert_eq!(negotiate(Some("2025-06-18")), "2025-06-18");
        assert_eq!(negotiate(Some("2025-03-26")), "2025-03-26");
        assert_eq!(negotiate(Some("2025-11-25")), "2025-11-25");
        assert_eq!(negotiate(Some("2024-11-05")), "2025-11-25");
        assert_eq!(negotiate(Some("garbage")), "2025-11-25");
        assert_eq!(negotiate(Some("")), "2025-11-25");
        assert_eq!(negotiate(None), "2025-11-25");
    }

    #[test]
    fn parses_requests_and_notifications() {
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#),
            Incoming::Request {
                id: json!(7),
                method: "ping".into(),
                params: None
            }
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list","params":{}}"#),
            Incoming::Request {
                id: json!("a"),
                method: "tools/list".into(),
                params: Some(json!({}))
            }
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            Incoming::Notification {
                method: "notifications/initialized".into(),
                params: None
            }
        );
    }

    #[test]
    fn rejects_malformed_input_with_the_right_codes() {
        let code = |line: &str| match parse(line) {
            Incoming::Invalid { code, .. } => code,
            other => panic!("{line}: {other:?}"),
        };
        assert_eq!(code("not json"), PARSE_ERROR);
        assert_eq!(code(""), PARSE_ERROR);
        assert_eq!(code("[]"), INVALID_REQUEST);
        assert_eq!(
            code(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#),
            INVALID_REQUEST
        );
        assert_eq!(code("42"), INVALID_REQUEST);
        assert_eq!(code(r#"{"id":1,"method":"ping"}"#), INVALID_REQUEST);
        assert_eq!(
            code(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#),
            INVALID_REQUEST
        );
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1}"#), INVALID_REQUEST);
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"method":5}"#),
            INVALID_REQUEST
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#),
            INVALID_REQUEST
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#),
            INVALID_REQUEST
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#),
            INVALID_REQUEST
        );
    }

    #[test]
    fn keeps_the_id_of_a_bad_request_when_it_is_usable() {
        match parse(r#"{"jsonrpc":"2.0","id":9,"method":5}"#) {
            Incoming::Invalid { id, .. } => assert_eq!(id, json!(9)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn answers_to_us_are_ignored() {
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#),
            Incoming::Response
        );
    }

    #[test]
    fn replies_carry_the_request_id() {
        let ok: Value = serde_json::from_str(&result(&json!("x"), json!({"a": 1}))).unwrap();
        assert_eq!(ok["id"], "x");
        assert_eq!(ok["result"]["a"], 1);
        let err: Value = serde_json::from_str(&error(&json!(3), METHOD_NOT_FOUND, "no")).unwrap();
        assert_eq!(err["error"]["code"], -32601);
        assert_eq!(err["id"], 3);
    }
}
