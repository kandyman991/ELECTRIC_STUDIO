//! Electric Studio's local assistant (AI1): explains a project by calling the registry's
//! read-only queries, with a model served by a local provider (Ollama).
//!
//! The assistant is an optional **consumer** of the engineering model, never a source of truth
//! and never able to change it. It is off unless a person turns it on for a project; it talks
//! only to a provider on this computer; everything it may do is enforced by this crate's code
//! (see [`engine`]), not by what the model is told.
//!
//! Layers, each independent of the next:
//! - [`endpoint`], [`http`]: a loopback-only HTTP/1.1 client (no redirects, bounded, cancellable);
//! - [`provider`]: the minimal provider interface; [`ollama`] implements it (and `mock`, for
//!   tests, behind the `mock` feature);
//! - [`engine`]: one question on a project snapshot, through the allowlisted queries;
//! - [`assistant`]: the conversation on background threads, as the app holds it;
//! - [`settings`]: endpoint, model and per-project policy, outside the project folder.

pub mod assistant;
pub mod endpoint;
pub mod engine;
pub mod error;
pub mod http;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod ollama;
pub mod provider;
pub mod settings;

pub use assistant::{Assistant, Entry, EntryState, ProviderState};
pub use endpoint::Endpoint;
pub use engine::{ALLOWLIST, Answer, Limits, Snapshot};
pub use error::{AssistError, Result};
pub use provider::Provider;
pub use settings::{Excluded, ProjectPolicy, Settings};

/// The Ollama provider at the configured endpoint (refused unless it is a loopback address).
pub fn ollama(endpoint: &str) -> Result<ollama::Ollama> {
    Ok(ollama::Ollama::new(Endpoint::parse(endpoint)?))
}
