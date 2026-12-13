use std::io::{self, Write};
use std::process::ExitCode;

use pdm_mcp::config::Config;
use pdm_mcp::{launch, server};

fn main() -> ExitCode {
    // Before anything is started: programs started later must not inherit the
    // agent host's pipes.
    launch::keep_stdio_private();
    // stdout is the protocol channel, so anything else goes to stderr.
    std::panic::set_hook(Box::new(|info| {
        // `eprintln!` would panic again if stderr is closed.
        let _ = writeln!(io::stderr(), "pdm-mcp: internal error: {info}");
    }));

    let cfg = match Config::production() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("pdm-mcp: {e}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("pdm-mcp {} ready", env!("CARGO_PKG_VERSION"));
    #[cfg(feature = "local-test-hosts")]
    eprintln!("pdm-mcp: test build, links to this computer are allowed");
    match server::run(cfg, io::stdin(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pdm-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
