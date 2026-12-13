//! Everything the server needs to know about its surroundings.

use std::path::PathBuf;
use std::sync::Arc;

use crate::identity::{DaemonCheck, ServerCheck};
use crate::paths;

pub const IPC_PIPE: &str = r"\\.\pipe\pdm-daemon-ipc-v1";
pub const EVENTS_PIPE: &str = r"\\.\pipe\pdm-daemon-events-v1";

pub struct Config {
    pub ipc_pipe: String,
    pub events_pipe: String,
    /// Folder holding `pdm-mcp.exe`; `pdmd.exe` and the UI are looked up here.
    pub app_dir: PathBuf,
    /// PDM's `ui-settings.json`.
    pub settings_path: PathBuf,
    /// `None` turns the audit log off.
    pub log_path: Option<PathBuf>,
    pub check: Arc<dyn ServerCheck>,
}

impl Config {
    /// The configuration of the shipped program. There are no environment
    /// variables or arguments that change it.
    pub fn production() -> Result<Config, String> {
        let exe = std::env::current_exe().map_err(|e| format!("cannot locate pdm-mcp.exe: {e}"))?;
        let app_dir = exe
            .parent()
            .ok_or("pdm-mcp.exe has no parent folder")?
            .to_path_buf();
        let roaming = paths::roaming_app_data().ok_or("cannot locate the AppData folder")?;
        let log_path = paths::local_app_data().map(|p| p.join("pdm").join("mcp.log"));
        Ok(Config {
            ipc_pipe: IPC_PIPE.to_string(),
            events_pipe: EVENTS_PIPE.to_string(),
            check: Arc::new(DaemonCheck::beside(&app_dir)),
            app_dir,
            settings_path: roaming.join("pdm").join("ui-settings.json"),
            log_path,
        })
    }
}
