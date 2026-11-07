//! clockblock client core.
//!
//! Holds every client-side decision (rule evaluation, budgets, leases,
//! offline allowance, debt, bypass) and talks to platform adapters through
//! the traits in [`ports`]. Runs as a daemon on desktop and as an embedded
//! library (UniFFI) on mobile. See `docs/client.md`.

pub mod ports;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
