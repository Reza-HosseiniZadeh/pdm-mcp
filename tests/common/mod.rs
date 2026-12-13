//! Helpers shared by the integration tests.
#![allow(dead_code)]

pub mod fake_daemon;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use pdm_mcp::config::Config;
use pdm_mcp::error::{Error, Result};
use pdm_mcp::handlers::{Handlers, Interrupt};
use pdm_mcp::identity::ServerCheck;
use serde_json::{json, Value};

pub use fake_daemon::FakeDaemon;

/// Trusts every pipe server; the real check is covered in identity_real.rs.
pub struct TrustAll;

impl ServerCheck for TrustAll {
    fn verify(&self, _: &File) -> Result<()> {
        Ok(())
    }
}

pub struct RefuseAll;

impl ServerCheck for RefuseAll {
    fn verify(&self, _: &File) -> Result<()> {
        Err(Error::Identity("test refusal".into()))
    }
}

pub struct NeverInterrupted;

impl Interrupt for NeverInterrupted {
    fn interrupted(&mut self) -> bool {
        false
    }
}

/// Reports an interruption after `polls` checks.
pub struct InterruptAfter(pub u32);

impl Interrupt for InterruptAfter {
    fn interrupted(&mut self) -> bool {
        if self.0 == 0 {
            true
        } else {
            self.0 -= 1;
            false
        }
    }
}

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(tag: &str) -> Scratch {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pdm-mcp-test-{}-{}-{tag}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn unique_prefix(tag: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "pdm-mcp-test-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// The id every test install has.
pub const INSTALL_ID: &str = "00112233445566778899aabbccddeeff";

/// Writes the settings and the install id next to them, so that the switches
/// count.
pub fn write_settings(path: &Path, enabled: bool, auto: bool) {
    std::fs::write(
        path,
        json!({
            "McpEnabled": enabled,
            "McpAutoConfirm": auto,
            "McpConsentFor": INSTALL_ID,
            "Language": "en",
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(path.with_file_name("mcp-install-id"), INSTALL_ID).unwrap();
}

/// The pretend daemon program built by `cargo build --examples`.
pub fn fake_pdmd_exe() -> PathBuf {
    let test_exe = std::env::current_exe().unwrap();
    // target/<profile>/deps/<test>.exe -> target/<profile>/examples/fake_pdmd.exe
    let profile = test_exe.parent().unwrap().parent().unwrap();
    let path = std::env::var_os("PDM_FAKE_PDMD")
        .map(PathBuf::from)
        .unwrap_or_else(|| profile.join("examples").join("fake_pdmd.exe"));
    assert!(
        path.exists(),
        "build the example first: cargo build --examples ({path:?})"
    );
    path
}

pub struct Rig {
    pub fake: FakeDaemon,
    pub dir: Scratch,
    pub cfg: Config,
}

impl Rig {
    /// A fake daemon plus a configuration pointing at it, with agent access
    /// switched on.
    pub fn new(auto_confirm: bool) -> Rig {
        Rig::with_check(auto_confirm, Arc::new(TrustAll))
    }

    pub fn with_check(auto_confirm: bool, check: Arc<dyn ServerCheck>) -> Rig {
        let fake = FakeDaemon::start(&unique_prefix("rig"));
        let dir = Scratch::new("rig");
        let settings = dir.path("ui-settings.json");
        write_settings(&settings, true, auto_confirm);
        let cfg = Config {
            ipc_pipe: fake.ipc_name.clone(),
            events_pipe: fake.events_name.clone(),
            app_dir: dir.0.clone(),
            settings_path: settings,
            log_path: Some(dir.path("mcp.log")),
            check,
        };
        Rig { fake, dir, cfg }
    }

    pub fn set_gate(&self, enabled: bool, auto: bool) {
        write_settings(&self.cfg.settings_path, enabled, auto);
    }

    pub fn call(&self, name: &str, args: Value) -> Result<Value> {
        Handlers::new().call(&self.cfg, &mut NeverInterrupted, name, Some(&args))
    }

    pub fn call_with(&self, h: &mut Handlers, name: &str, args: Value) -> Result<Value> {
        h.call(&self.cfg, &mut NeverInterrupted, name, Some(&args))
    }
}

impl Rig {
    /// A second `Config` over the same fake daemon, for a `Server`.
    pub fn cfg_clone(&self) -> Config {
        Config {
            ipc_pipe: self.cfg.ipc_pipe.clone(),
            events_pipe: self.cfg.events_pipe.clone(),
            app_dir: self.cfg.app_dir.clone(),
            settings_path: self.cfg.settings_path.clone(),
            log_path: self.cfg.log_path.clone(),
            check: self.cfg.check.clone(),
        }
    }
}
