//! The user's switches, read from PDM's `ui-settings.json`.
//!
//! The file is the UI's own settings store. Anything unexpected reads as
//! "off", so a damaged or missing file can never turn agent access on.
//!
//! The switches count only while the settings name this install: PDM writes
//! a random id to `mcp-install-id` next to this program and records the same
//! id as `McpConsentFor`. A reinstall, a restored profile or a copied settings
//! file therefore starts with MCP off. The id is not a secret.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

const MAX_BYTES: u64 = 1024 * 1024;
const INSTALL_ID_FILE: &str = "mcp-install-id";
const INSTALL_ID_LEN: usize = 32;
const MAX_INSTALL_ID_BYTES: u64 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gate {
    /// Agents may use PDM at all.
    pub enabled: bool,
    /// Links are added without asking the user in the PDM window.
    pub auto_confirm: bool,
}

/// Reads the switches. Called on every tool call so a change in PDM
/// Settings takes effect at once.
pub fn read(settings_path: &Path, app_dir: &Path) -> Gate {
    let Some(install_id) = read_capped(&app_dir.join(INSTALL_ID_FILE), MAX_INSTALL_ID_BYTES)
        .filter(|id| is_install_id(id))
    else {
        return Gate::default();
    };
    match read_capped(settings_path, MAX_BYTES) {
        Some(bytes) => parse(&bytes, &install_id),
        None => Gate::default(),
    }
}

/// The whole file, or `None` when it cannot be read or is longer than `max`.
fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// Exactly 32 lowercase hex digits.
fn is_install_id(bytes: &[u8]) -> bool {
    bytes.len() == INSTALL_ID_LEN && bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse(bytes: &[u8], install_id: &[u8]) -> Gate {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(bytes) else {
        return Gate::default();
    };
    let consented =
        matches!(map.get("McpConsentFor"), Some(Value::String(id)) if id.as_bytes() == install_id);
    if !consented {
        return Gate::default();
    }
    let on = |key: &str| map.get(key) == Some(&Value::Bool(true));
    Gate {
        enabled: on("McpEnabled"),
        auto_confirm: on("McpAutoConfirm"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn gate(json: &str) -> Gate {
        parse(json.as_bytes(), ID.as_bytes())
    }

    fn with_consent(switches: &str) -> String {
        format!(r#"{{"McpConsentFor":"{ID}",{switches}}}"#)
    }

    #[test]
    fn both_switches_must_be_the_boolean_true() {
        let on = |switches: &str| gate(&with_consent(switches));
        assert_eq!(
            on(r#""McpEnabled":true,"McpAutoConfirm":true"#),
            Gate {
                enabled: true,
                auto_confirm: true
            }
        );
        assert_eq!(
            on(r#""McpEnabled":true"#),
            Gate {
                enabled: true,
                auto_confirm: false
            }
        );
        assert_eq!(
            on(r#""McpEnabled":false,"McpAutoConfirm":true"#),
            Gate {
                enabled: false,
                auto_confirm: true
            }
        );
    }

    #[test]
    fn anything_else_reads_as_off() {
        for json in [
            "",
            "{}",
            "[]",
            "null",
            "not json",
            r#"{"McpEnabled":"true"}"#,
            r#"{"McpEnabled":1}"#,
            r#"{"McpEnabled":null}"#,
            r#"{"mcpenabled":true}"#,
            r#"{"McpEnabled":true"#,
            r#"{"Other":{"McpEnabled":true}}"#,
        ] {
            assert_eq!(gate(json), Gate::default(), "{json:?}");
        }
        for switches in [
            r#""McpEnabled":"true""#,
            r#""McpEnabled":1"#,
            r#""McpEnabled":null"#,
        ] {
            assert_eq!(gate(&with_consent(switches)), Gate::default(), "{switches}");
        }
    }

    #[test]
    fn the_switches_need_the_consent_of_this_install() {
        let id = ID.to_uppercase();
        let other = "0123456789abcdef0123456789abcdee";
        for consent in [
            r#""McpConsentFor":null,"#.to_string(),
            r#""McpConsentFor":true,"#.to_string(),
            r#""McpConsentFor":["0123456789abcdef0123456789abcdef"],"#.to_string(),
            r#""McpConsentFor":"","#.to_string(),
            format!(r#""McpConsentFor":"{id}","#),
            format!(r#""McpConsentFor":"{other}","#),
            format!(r#""McpConsentFor":"{ID} ","#),
            String::new(),
        ] {
            let json = format!(r#"{{{consent}"McpEnabled":true,"McpAutoConfirm":true}}"#);
            assert_eq!(gate(&json), Gate::default(), "{json}");
        }
    }

    #[test]
    fn a_byte_order_mark_is_tolerated() {
        let mut bytes = b"\xef\xbb\xbf".to_vec();
        bytes.extend_from_slice(with_consent(r#""McpEnabled":true"#).as_bytes());
        assert!(parse(&bytes, ID.as_bytes()).enabled);
    }

    #[test]
    fn only_a_32_digit_lowercase_hex_id_is_an_install_id() {
        assert!(is_install_id(ID.as_bytes()));
        for bad in [
            "",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcdef\n",
        ] {
            assert!(!is_install_id(bad.as_bytes()), "{bad:?}");
        }
    }

    #[test]
    fn missing_malformed_and_oversized_files_read_as_off() {
        let dir = std::env::temp_dir().join(format!("pdm-mcp-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("ui-settings.json");
        let id_file = dir.join(INSTALL_ID_FILE);
        let consent = with_consent(r#""McpEnabled":true"#);

        assert_eq!(read(&dir.join("absent.json"), &dir), Gate::default());

        std::fs::write(&settings, &consent).unwrap();
        assert_eq!(read(&settings, &dir), Gate::default(), "no id file");

        for id in [
            "0123456789abcdef0123456789abcdee",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcdef\n",
            &"0123456789abcdef0123456789abcdef".repeat(3),
        ] {
            std::fs::write(&id_file, id).unwrap();
            assert_eq!(read(&settings, &dir), Gate::default(), "{id:?}");
        }

        std::fs::write(&id_file, ID).unwrap();
        assert!(read(&settings, &dir).enabled);

        let mut big = format!(r#"{{"McpConsentFor":"{ID}","McpEnabled":true,"pad":""#);
        big.push_str(&"x".repeat(MAX_BYTES as usize));
        big.push_str("\"}");
        std::fs::write(&settings, big).unwrap();
        assert_eq!(read(&settings, &dir), Gate::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
