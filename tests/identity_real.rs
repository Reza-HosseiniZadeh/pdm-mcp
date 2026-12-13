//! The real identity check against real processes: a server that is not the
//! installed `pdmd.exe` must be refused before anything is sent.

mod common;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use common::{fake_pdmd_exe, unique_prefix, write_settings, NeverInterrupted, Scratch};
use pdm_mcp::config::Config;
use pdm_mcp::error::Error;
use pdm_mcp::handlers::Handlers;
use pdm_mcp::identity::DaemonCheck;
use serde_json::json;

struct Serving {
    child: Child,
    prefix: String,
}

impl Serving {
    fn start(exe: &Path) -> Serving {
        let prefix = unique_prefix("real");
        let mut child = Command::new(exe)
            .arg(&prefix)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "ready");
        Serving { child, prefix }
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn config(dir: &Scratch, serving: &Serving) -> Config {
    let settings = dir.path("ui-settings.json");
    write_settings(&settings, true, true);
    Config {
        ipc_pipe: format!(r"\\.\pipe\{}-ipc", serving.prefix),
        events_pipe: format!(r"\\.\pipe\{}-events", serving.prefix),
        app_dir: dir.0.clone(),
        settings_path: settings,
        log_path: None,
        check: Arc::new(DaemonCheck::beside(&dir.0)),
    }
}

fn stats(cfg: &Config) -> pdm_mcp::error::Result<serde_json::Value> {
    Handlers::new().call(
        cfg,
        &mut NeverInterrupted,
        "get_statistics",
        Some(&json!({})),
    )
}

#[test]
fn a_server_that_is_not_pdmd_exe_is_refused() {
    let dir = Scratch::new("squat");
    // The expected daemon exists next to us, but it is not what serves.
    std::fs::copy(fake_pdmd_exe(), dir.path("pdmd.exe")).unwrap();
    let squatter = Serving::start(&fake_pdmd_exe());
    let err = stats(&config(&dir, &squatter)).unwrap_err();
    assert!(matches!(err, Error::Identity(_)), "{err}");
}

#[test]
fn the_pdmd_exe_next_to_us_is_accepted() {
    let dir = Scratch::new("genuine");
    let genuine = dir.path("pdmd.exe");
    std::fs::copy(fake_pdmd_exe(), &genuine).unwrap();
    let serving = Serving::start(&genuine);
    let out = stats(&config(&dir, &serving)).unwrap();
    assert_eq!(out["downloads"]["total"], 0);
}

#[test]
fn a_same_named_copy_in_another_folder_is_refused() {
    let dir = Scratch::new("elsewhere");
    let other = Scratch::new("elsewhere-other");
    std::fs::copy(fake_pdmd_exe(), dir.path("pdmd.exe")).unwrap();
    let impostor_exe = other.path("pdmd.exe");
    std::fs::copy(fake_pdmd_exe(), &impostor_exe).unwrap();
    let impostor = Serving::start(&impostor_exe);
    let err = stats(&config(&dir, &impostor)).unwrap_err();
    assert!(matches!(err, Error::Identity(_)), "{err}");
}

#[test]
fn no_pdmd_exe_beside_us_means_nothing_is_trusted() {
    let dir = Scratch::new("nodaemon");
    let squatter = Serving::start(&fake_pdmd_exe());
    let err = stats(&config(&dir, &squatter)).unwrap_err();
    assert!(matches!(err, Error::Identity(_)), "{err}");
}

#[test]
fn environment_variables_never_choose_which_program_is_started() {
    let dir = Scratch::new("env");
    let marker = dir.path("started.marker");
    std::env::set_var("PDM_DAEMON_PATH", fake_pdmd_exe());
    std::env::set_var("PDM_UI_EXE", fake_pdmd_exe());
    std::env::set_var("PDM_FAKE_MARKER", &marker);

    let settings = dir.path("ui-settings.json");
    write_settings(&settings, true, true);
    let cfg = Config {
        ipc_pipe: format!(r"\\.\pipe\{}-nobody", unique_prefix("env")),
        events_pipe: format!(r"\\.\pipe\{}-nobody-ev", unique_prefix("env")),
        app_dir: dir.0.clone(),
        settings_path: settings,
        log_path: None,
        check: Arc::new(DaemonCheck::beside(&dir.0)),
    };
    let mut handlers = Handlers::new();
    let err = handlers
        .call(
            &cfg,
            &mut NeverInterrupted,
            "get_statistics",
            Some(&json!({})),
        )
        .unwrap_err();
    assert!(matches!(err, Error::Unavailable(_)), "{err}");
    let _ = handlers.call(&cfg, &mut NeverInterrupted, "show_pdm", Some(&json!({})));

    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(
        !marker.exists(),
        "a program named by the environment was started"
    );
}
