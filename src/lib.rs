//! MCP server for Persian Download Manager.

#[cfg(all(feature = "local-test-hosts", not(debug_assertions)))]
compile_error!("the local-test-hosts feature is for debug test builds only");

pub mod args;
pub mod config;
pub mod daemon;
pub mod error;
pub mod events;
pub mod handlers;
pub mod host;
pub mod identity;
pub mod launch;
pub mod log;
pub mod paths;
pub mod pipe;
pub mod ratelimit;
pub mod rpc;
pub mod sanitize;
pub mod server;
pub mod settings;
pub mod tools;
