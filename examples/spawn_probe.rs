//! Does what the shipped program does at the start and then starts the PDM
//! window the same way a tool call would, so a test can check what the window
//! inherits. `spawn_probe <app-dir>` starts `pdm-ui.exe` from that folder and
//! exits at once.

use std::path::PathBuf;

use pdm_mcp::launch;

fn main() {
    launch::keep_stdio_private();
    let dir = std::env::args_os().nth(1).map(PathBuf::from).unwrap();
    launch::start_ui(&dir, false).unwrap();
}
