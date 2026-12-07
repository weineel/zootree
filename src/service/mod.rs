//! Service layer: lifecycle workflows and read-only queries as "request in, result out".
//!
//! Service functions never print, never prompt and never parse CLI types.
//! Lifecycle functions report progress through a [`RequestContext`]'s event sink and run
//! child processes with the caller's environment snapshot, so the CLI and the
//! Daemon can share the same code.

pub mod add_repo;
pub mod cleanup;
pub mod cleanup_recovery;
pub mod context;
pub mod create;
pub mod lifecycle;
pub mod prune;
pub mod reopen;
pub mod repos;
pub mod start;
pub mod workspace_query;

pub use context::{EnvRunner, EnvSnapshot, EventSink, RequestContext, ServiceEvent};
