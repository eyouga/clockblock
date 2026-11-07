//! Shared domain model for clockblock.
//!
//! Pure logic only: no I/O, no async, no real time. Used by both the server
//! and the client core so that permission checks and rule precedence give the
//! same answer everywhere. See `docs/` for the specification.

pub mod ids;
pub mod level;
pub mod permissions;
pub mod precedence;
pub mod serde_ms;
pub mod time;
