//! The one error type shared by every module.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// The arguments of a tool call were rejected.
    Invalid(String),
    /// The user has not enabled agent access in PDM.
    Disabled,
    /// A tool was called more often than allowed; the text says which one.
    RateLimited(&'static str),
    /// PDM's current settings do not allow this call.
    Refused(String),
    /// The process on the other end of a pipe is not the PDM daemon.
    Identity(String),
    /// PDM or one of its parts could not be reached.
    Unavailable(String),
    /// The daemon answered with an error.
    Daemon { code: String, message: String },
    /// The client cancelled the request or closed the connection.
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }

    pub fn unavailable(msg: impl Into<String>) -> Self {
        Error::Unavailable(msg.into())
    }

    /// Short stable word used in the log file.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Invalid(_) => "invalid_arguments",
            Error::Disabled => "disabled",
            Error::RateLimited(_) => "rate_limited",
            Error::Refused(_) => "refused",
            Error::Identity(_) => "identity",
            Error::Unavailable(_) => "unavailable",
            Error::Daemon { .. } => "daemon_error",
            Error::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(msg) => write!(f, "Invalid arguments: {msg}"),
            Error::Disabled => f.write_str(
                "Agent access is turned off. Ask the user to enable it in PDM \
                 Settings (MCP / AI agents), then try again.",
            ),
            Error::RateLimited(what) => write!(f, "{what} Wait a little and try again."),
            Error::Refused(msg) => f.write_str(msg),
            Error::Identity(msg) => write!(
                f,
                "Refused to talk to the process behind the PDM pipe: {msg}. \
                 Nothing was sent."
            ),
            Error::Unavailable(msg) => write!(f, "PDM is not available: {msg}"),
            Error::Daemon { code, message } => {
                if message.is_empty() {
                    write!(f, "PDM refused the request ({code}).")
                } else {
                    write!(f, "PDM refused the request ({code}): {message}")
                }
            }
            Error::Cancelled => f.write_str("The request was cancelled."),
        }
    }
}

impl std::error::Error for Error {}
