//! clockblock client core.
//!
//! Holds every client-side decision (rule evaluation, budgets, leases,
//! offline allowance, debt, bypass) and talks to platform adapters through
//! the traits in [`ports`]. Runs as a daemon on desktop and as an embedded
//! library (UniFFI) on mobile. See `docs/client.md`.

pub mod api;
pub mod engine;
pub mod ports;
pub mod presets;
pub mod store;
pub mod sync;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
