//! Starting the PDM daemon and window. Only programs that sit next to this
//! one are ever started; nothing is read from the environment.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows_sys::Win32::Foundation::{
    SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
};

use crate::error::{Error, Result};

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Stops programs started later from holding on to the pipes this program was
/// started with. `Stdio::null()` only changes what the child's own standard
/// handles are; on Windows the child still inherits every inheritable handle,
/// so a PDM window that stays open would keep the agent host's stdin/stdout/
/// stderr pipes open and the host would wait for them after this program
/// exits. Call once at the start of `main`, before anything is spawned.
pub fn keep_stdio_private() {
    let handles = [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        let handle = handle as HANDLE;
        // A process started without a standard handle has none to protect.
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            continue;
        }
        // SAFETY: plain Win32 call on a handle this process owns; it only
        // clears the inherit flag and does not close or change the handle.
        // A failure leaves the handle as it was, which is no worse than before.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

pub fn start_daemon(app_dir: &Path) -> Result<()> {
    let exe = app_dir.join("pdmd.exe");
    if !exe.is_file() {
        return Err(Error::unavailable(
            "the PDM service is not running and pdmd.exe was not found next to pdm-mcp.exe",
        ));
    }
    spawn(&exe, &[], app_dir)
}

/// The PDM window: `pdm-ui.exe` next to this program (installed layout) or in
/// its `ui` folder (portable layout).
pub fn ui_exe(app_dir: &Path) -> Option<PathBuf> {
    [
        app_dir.join("pdm-ui.exe"),
        app_dir.join("ui").join("pdm-ui.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Opens PDM. With `capture` the window starts the way a browser link starts
/// it, which is what makes a waiting download appear for confirmation.
pub fn start_ui(app_dir: &Path, capture: bool) -> Result<()> {
    let exe = ui_exe(app_dir)
        .ok_or_else(|| Error::unavailable("pdm-ui.exe was not found next to pdm-mcp.exe"))?;
    let args: &[&str] = if capture { &["--capture"] } else { &[] };
    spawn(&exe, args, exe.parent().unwrap_or(app_dir))
}

/// Starts a program detached from this one, with no console and no shared
/// stdio (stdout carries the MCP protocol). The program normally leaves the
/// agent host's job object so that closing the host does not stop it; if the
/// job forbids that, it starts inside the job.
fn spawn(exe: &Path, args: &[&str], dir: &Path) -> Result<()> {
    let start = |flags: u32| {
        Command::new(exe)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    start(base | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| start(base))
        .map(|_| ())
        .map_err(|e| Error::unavailable(format!("could not start {} ({e})", file_name(exe))))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
