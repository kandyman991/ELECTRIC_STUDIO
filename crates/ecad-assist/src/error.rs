//! Structured errors: every way a provider or the assistant can fail, each one a state the
//! interface can show, none a panic.

use thiserror::Error;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum AssistError {
    /// The assistant is off for this project (the default).
    #[error("the assistant is off for this project: a person turns it on in the assistant panel")]
    Disabled,
    /// The configured endpoint isn't an approved local (loopback) address.
    #[error("endpoint `{0}` refused: only http on this computer (127.0.0.1, ::1 or localhost) is allowed")]
    Endpoint(String),
    /// Nothing answers at the endpoint (not installed, not running, refused).
    #[error("no local provider at {endpoint}: {reason}")]
    Unavailable { endpoint: String, reason: String },
    /// A connection, response or overall deadline passed.
    #[error("timed out: {0}")]
    Timeout(String),
    /// The person (or a shutdown) stopped it.
    #[error("stopped")]
    Cancelled,
    /// The provider answered with an HTTP error.
    #[error("the provider answered {status}: {message}")]
    Http { status: u16, message: String },
    /// A redirect: never followed (no traffic leaves the approved endpoint).
    #[error("the provider answered with a redirect ({status}); redirects are never followed")]
    Redirect { status: u16 },
    /// The model isn't installed in the provider. Nothing is downloaded automatically.
    #[error("model `{0}` isn't available in the local provider (Electric Studio never downloads models)")]
    ModelNotFound(String),
    /// The model can't call tools, so it can't read the project.
    #[error("model `{0}` doesn't support tool calls, which the assistant needs to read the project; choose another")]
    NoTools(String),
    /// The provider's response couldn't be read (malformed, truncated, unexpected).
    #[error("malformed response: {0}")]
    Malformed(String),
    /// A bound was reached (response size, context size, queries, rounds).
    #[error("limit reached: {0}")]
    Limit(String),
    /// Another question is still being answered (one at a time).
    #[error("the assistant is still answering; stop it first")]
    Busy,
    /// The connection broke during the exchange.
    #[error("connection lost: {0}")]
    Disconnected(String),
    /// Local settings couldn't be read or written.
    #[error("assistant settings: {0}")]
    Settings(String),
}

pub type Result<T> = std::result::Result<T, AssistError>;
