//! A pretend daemon for the identity tests. It is a separate program so that
//! the pipe it serves belongs to a process with a different image path.
//!
//! `fake_pdmd <pipe-prefix>` serves until its stdin closes. Without an
//! argument, or with a flag such as `--capture`, it only adds a line to the
//! file named by `PDM_FAKE_MARKER`, or to `started.marker` in its working
//! folder (used to prove that nothing starts it, and how often something
//! does). With `PDM_FAKE_LINGER_SECS` it then stays alive for that long and
//! writes its process id to `PDM_FAKE_PID_FILE`.

#[path = "../tests/common/fake_daemon.rs"]
mod fake_daemon;

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(prefix) = args.next().filter(|arg| !arg.starts_with("--")) else {
        let marker = std::env::var_os("PDM_FAKE_MARKER")
            .map_or_else(|| PathBuf::from("started.marker"), PathBuf::from);
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(marker) {
            let _ = writeln!(file, "started");
        }
        // Stays alive like a PDM window does, and says which process it is, so
        // that a test can check it is still running.
        if let Some(secs) = std::env::var("PDM_FAKE_LINGER_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            let pid_file = std::env::var_os("PDM_FAKE_PID_FILE")
                .map_or_else(|| PathBuf::from("child.pid"), PathBuf::from);
            let _ = std::fs::write(pid_file, std::process::id().to_string());
            std::thread::sleep(std::time::Duration::from_secs(secs));
        }
        return;
    };
    let daemon = fake_daemon::FakeDaemon::start(&prefix);
    println!("ready");
    let mut sink = [0u8; 64];
    while std::io::stdin()
        .read(&mut sink)
        .map(|n| n > 0)
        .unwrap_or(false)
    {}
    drop(daemon);
}
