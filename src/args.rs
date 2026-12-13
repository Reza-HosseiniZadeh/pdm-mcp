//! Strict reading of tool arguments: unknown keys, wrong types and values
//! out of range are all rejected.

use serde_json::{Map, Value};

use crate::error::{Error, Result};

pub struct Args<'a> {
    map: Option<&'a Map<String, Value>>,
}

impl<'a> Args<'a> {
    /// `value` is the `arguments` member of the call; only `allowed` keys may
    /// appear in it.
    pub fn new(value: Option<&'a Value>, allowed: &[&str]) -> Result<Args<'a>> {
        let map = match value {
            None | Some(Value::Null) => None,
            Some(Value::Object(map)) => Some(map),
            Some(_) => return Err(Error::invalid("arguments must be an object")),
        };
        if let Some(map) = map {
            if let Some(unknown) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
                return Err(Error::invalid(format!(
                    "unknown argument \"{}\"",
                    unknown.chars().take(40).collect::<String>()
                )));
            }
        }
        Ok(Args { map })
    }

    pub fn raw(&self, key: &str) -> Option<&'a Value> {
        self.map.and_then(|m| m.get(key))
    }

    pub fn text(&self, key: &str, max_bytes: usize) -> Result<Option<&'a str>> {
        let Some(value) = self.raw(key) else {
            return Ok(None);
        };
        let text = value
            .as_str()
            .ok_or_else(|| Error::invalid(format!("{key} must be a string")))?;
        if text.len() > max_bytes {
            return Err(Error::invalid(format!(
                "{key} is longer than {max_bytes} bytes"
            )));
        }
        if text.chars().any(char::is_control) {
            return Err(Error::invalid(format!("{key} contains control characters")));
        }
        Ok(Some(text))
    }

    pub fn required_text(&self, key: &str, max_bytes: usize) -> Result<&'a str> {
        self.text(key, max_bytes)?
            .ok_or_else(|| Error::invalid(format!("{key} is required")))
    }

    pub fn int(&self, key: &str, min: i64, max: i64) -> Result<Option<i64>> {
        let Some(value) = self.raw(key) else {
            return Ok(None);
        };
        let n = value
            .as_i64()
            .ok_or_else(|| Error::invalid(format!("{key} must be a whole number")))?;
        if !(min..=max).contains(&n) {
            return Err(Error::invalid(format!(
                "{key} must be between {min} and {max}"
            )));
        }
        Ok(Some(n))
    }

    pub fn number(&self, key: &str, min: f64, max: f64) -> Result<Option<f64>> {
        let Some(value) = self.raw(key) else {
            return Ok(None);
        };
        let n = value
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| Error::invalid(format!("{key} must be a number")))?;
        if !(min..=max).contains(&n) {
            return Err(Error::invalid(format!(
                "{key} must be between {min} and {max}"
            )));
        }
        Ok(Some(n))
    }

    pub fn flag(&self, key: &str) -> Result<Option<bool>> {
        match self.raw(key) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(Error::invalid(format!("{key} must be true or false"))),
        }
    }

    /// A list of download ids, without duplicates.
    pub fn ids(&self, key: &str, max_items: usize) -> Result<Option<Vec<u64>>> {
        let Some(value) = self.raw(key) else {
            return Ok(None);
        };
        let list = value
            .as_array()
            .ok_or_else(|| Error::invalid(format!("{key} must be a list of ids")))?;
        if list.is_empty() || list.len() > max_items {
            return Err(Error::invalid(format!(
                "{key} must hold between 1 and {max_items} ids"
            )));
        }
        let mut ids = Vec::with_capacity(list.len());
        for item in list {
            let id = item
                .as_u64()
                .ok_or_else(|| Error::invalid(format!("{key} must contain download ids")))?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(Some(ids))
    }

    pub fn id(&self, key: &str) -> Result<u64> {
        self.raw(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| Error::invalid(format!("{key} must be a download id")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_or_null_arguments_are_empty() {
        assert!(Args::new(None, &[]).is_ok());
        assert!(Args::new(Some(&Value::Null), &[]).is_ok());
        assert!(Args::new(Some(&json!([])), &[]).is_err());
        assert!(Args::new(Some(&json!("x")), &[]).is_err());
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let v = json!({"url": "a", "folder": "C:\\"});
        let err = Args::new(Some(&v), &["url"]).err().unwrap();
        assert!(err.to_string().contains("folder"));
    }

    #[test]
    fn text_checks_type_length_and_control_characters() {
        let v = json!({"a": "abc", "n": 1, "c": "a\u{1}b", "long": "xxxx"});
        let args = Args::new(Some(&v), &["a", "n", "c", "long", "missing"]).unwrap();
        assert_eq!(args.text("a", 3).unwrap(), Some("abc"));
        assert_eq!(args.text("missing", 3).unwrap(), None);
        assert!(args.text("n", 10).is_err());
        assert!(args.text("c", 10).is_err());
        assert!(args.text("long", 3).is_err());
        assert!(args.required_text("missing", 3).is_err());
    }

    #[test]
    fn integers_must_be_whole_and_in_range() {
        let v = json!({"ok": 5, "float": 5.5, "whole_float": 5.0, "low": 0, "text": "5"});
        let args = Args::new(Some(&v), &["ok", "float", "whole_float", "low", "text"]).unwrap();
        assert_eq!(args.int("ok", 1, 10).unwrap(), Some(5));
        assert!(args.int("float", 1, 10).is_err());
        assert!(args.int("whole_float", 1, 10).is_err());
        assert!(args.int("low", 1, 10).is_err());
        assert!(args.int("text", 1, 10).is_err());
    }

    #[test]
    fn numbers_reject_out_of_range_values() {
        let v = json!({"a": 2.5, "neg": -1, "big": 1e9, "s": "1"});
        let args = Args::new(Some(&v), &["a", "neg", "big", "s"]).unwrap();
        assert_eq!(args.number("a", 0.0, 100.0).unwrap(), Some(2.5));
        assert!(args.number("neg", 0.0, 100.0).is_err());
        assert!(args.number("big", 0.0, 100.0).is_err());
        assert!(args.number("s", 0.0, 100.0).is_err());
    }

    #[test]
    fn flags_must_be_booleans() {
        let v = json!({"yes": true, "bad": "true", "num": 1});
        let args = Args::new(Some(&v), &["yes", "bad", "num"]).unwrap();
        assert_eq!(args.flag("yes").unwrap(), Some(true));
        assert!(args.flag("bad").is_err());
        assert!(args.flag("num").is_err());
        assert_eq!(args.flag("absent").unwrap(), None);
    }

    #[test]
    fn id_lists_are_bounded_and_deduplicated() {
        let v = json!({"ids": [3, 1, 3], "empty": [], "neg": [-1], "str": ["1"], "many": [1,2,3], "one": 1});
        let args = Args::new(Some(&v), &["ids", "empty", "neg", "str", "many", "one"]).unwrap();
        assert_eq!(args.ids("ids", 5).unwrap(), Some(vec![3, 1]));
        assert!(args.ids("empty", 5).is_err());
        assert!(args.ids("neg", 5).is_err());
        assert!(args.ids("str", 5).is_err());
        assert!(args.ids("many", 2).is_err());
        assert!(args.ids("one", 5).is_err());
    }
}
