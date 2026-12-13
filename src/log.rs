//! The audit log: one line per tool call, with no links, file names or titles.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 1024 * 1024;

pub struct Log {
    path: Option<PathBuf>,
}

impl Log {
    pub fn new(path: PathBuf) -> Self {
        Log { path: Some(path) }
    }

    pub fn disabled() -> Self {
        Log { path: None }
    }

    /// Appends `<utc time> <what> <result>`. Failures to write are ignored:
    /// logging must never break a tool call.
    pub fn record(&self, what: &str, result: &str) {
        let Some(path) = &self.path else { return };
        let line = format!("{} {what} {result}\n", utc_timestamp(SystemTime::now()));
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if fs::metadata(path).is_ok_and(|m| m.len() >= MAX_BYTES) {
            let _ = fs::rename(path, path.with_extension("log.1"));
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// `2026-12-11T09:30:05Z`
fn utc_timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Days since 1970-01-01 to a calendar date (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn formats_known_instants() {
        let at = |secs| utc_timestamp(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_796_981_405), "2026-12-11T09:30:05Z");
    }

    #[test]
    fn rotates_once_the_file_is_full_and_keeps_one_old_copy() {
        let dir = std::env::temp_dir().join(format!("pdm-mcp-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mcp.log");
        fs::write(&path, vec![b'x'; MAX_BYTES as usize]).unwrap();

        let log = Log::new(path.clone());
        log.record("list_downloads", "ok");

        let fresh = fs::read_to_string(&path).unwrap();
        assert_eq!(fresh.lines().count(), 1);
        assert!(fresh.trim_end().ends_with("list_downloads ok"));
        assert_eq!(
            fs::metadata(dir.join("mcp.log.1")).unwrap().len(),
            MAX_BYTES
        );

        // A second rotation replaces the old copy instead of adding more files.
        fs::write(&path, vec![b'y'; MAX_BYTES as usize]).unwrap();
        log.record("get_download", "ok");
        assert_eq!(fs::read(dir.join("mcp.log.1")).unwrap()[0], b'y');
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}
