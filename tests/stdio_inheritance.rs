//! Programs the server starts must not hold on to the pipes it was started
//! with. Seen live: the agent host kept waiting for the server's stdout after
//! the server had exited, because the PDM window it started had inherited the
//! pipe.

mod common;

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::{fake_pdmd_exe, Scratch};
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

fn spawn_probe_exe() -> PathBuf {
    let test_exe = std::env::current_exe().unwrap();
    let profile = test_exe.parent().unwrap().parent().unwrap();
    let path = std::env::var_os("PDM_SPAWN_PROBE")
        .map(PathBuf::from)
        .unwrap_or_else(|| profile.join("examples").join("spawn_probe.exe"));
    assert!(
        path.exists(),
        "build the example first: cargo build --examples ({path:?})"
    );
    path
}

/// Reads a pipe to its end on its own thread; the result arrives when the
/// last copy of the write end is closed.
fn read_to_end(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut all = Vec::new();
        let _ = pipe.read_to_end(&mut all);
        let _ = tx.send(all);
    });
    rx
}

fn wait_for_file(path: &std::path::Path) -> String {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if let Ok(text) = std::fs::read_to_string(path) {
            if !text.is_empty() {
                return text;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("{path:?} was not written");
}

#[test]
fn a_program_the_server_starts_does_not_keep_the_clients_pipes_open() {
    let dir = Scratch::new("inherit");
    // The window the probe starts stays alive for a while, like the real one.
    std::fs::copy(fake_pdmd_exe(), dir.path("pdm-ui.exe")).unwrap();
    let pid_file = dir.path("child.pid");

    let mut probe = Command::new(spawn_probe_exe())
        .arg(&dir.0)
        .env("PDM_FAKE_LINGER_SECS", "20")
        .env("PDM_FAKE_PID_FILE", &pid_file)
        .env("PDM_FAKE_MARKER", dir.path("started.marker"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = read_to_end(probe.stdout.take().unwrap());
    let stderr = read_to_end(probe.stderr.take().unwrap());

    let pid: u32 = wait_for_file(&pid_file).trim().parse().unwrap();
    assert!(probe.wait().unwrap().success());

    // The client sees the end of both pipes at once, although the window it
    // was started with is still running.
    let ended = (
        stdout.recv_timeout(Duration::from_secs(8)),
        stderr.recv_timeout(Duration::from_secs(8)),
    );
    // SAFETY: plain Win32 calls; the handle is closed below.
    let (alive, handle) = unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid);
        (
            !handle.is_null() && WaitForSingleObject(handle, 0) == WAIT_TIMEOUT,
            handle,
        )
    };
    if !handle.is_null() {
        // SAFETY: stops the 20-second sleeper and closes the handle opened above.
        unsafe {
            TerminateProcess(handle, 0);
            CloseHandle(handle);
        }
    }
    assert!(alive, "the started program should still be running");
    assert!(ended.0.is_ok(), "stdout stayed open after the server ended");
    assert!(ended.1.is_ok(), "stderr stayed open after the server ended");
}

#[test]
fn the_shipped_program_clears_inheritance_before_it_starts_anything() {
    let main = include_str!("../src/main.rs").replace("\r\n", "\n");
    let guard = main
        .find("launch::keep_stdio_private();")
        .expect("main must call it");
    let config = main.find("Config::production()").unwrap();
    let serve = main.find("server::run(").unwrap();
    assert!(guard < config && guard < serve);
}
