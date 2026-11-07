//! Injectable time (AGENTS.md: "Time is injectable").
//!
//! All time-dependent code takes a [`Clock`]. Tests use [`FakeClock`] and never
//! sleep on real time.

use std::sync::Mutex;
use std::time::Duration;

/// Nanoseconds from an arbitrary, per-boot monotonic origin.
///
/// Used for offline accounting: wall clocks can be changed by the user,
/// monotonic time cannot ([budgets.md §4 "Clock integrity"](../../docs/budgets.md)).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MonotonicNanos(pub u64);

impl MonotonicNanos {
    pub fn saturating_since(self, earlier: MonotonicNanos) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }
}

/// Wall-clock time as Unix milliseconds (UTC).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct UnixMillis(pub i64);

/// Both clocks captured at the same instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Timestamp {
    pub wall: UnixMillis,
    pub mono: MonotonicNanos,
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

/// Real clock. The monotonic origin is the moment this value is created.
pub struct SystemClock {
    origin: std::time::Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: std::time::Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mono = self.origin.elapsed().as_nanos() as u64;
        Timestamp {
            wall: UnixMillis(wall),
            mono: MonotonicNanos(mono),
        }
    }
}

/// Manually driven clock for tests and simulations.
pub struct FakeClock {
    inner: Mutex<Timestamp>,
}

impl FakeClock {
    pub fn new(wall: UnixMillis) -> Self {
        Self {
            inner: Mutex::new(Timestamp {
                wall,
                mono: MonotonicNanos(0),
            }),
        }
    }

    /// Advances both clocks.
    pub fn advance(&self, by: Duration) {
        let mut t = self.inner.lock().expect("clock poisoned");
        t.wall.0 += by.as_millis() as i64;
        t.mono.0 += by.as_nanos() as u64;
    }

    /// Changes only the wall clock, like a user editing the system time.
    pub fn set_wall(&self, wall: UnixMillis) {
        self.inner.lock().expect("clock poisoned").wall = wall;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        *self.inner.lock().expect("clock poisoned")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_change_does_not_affect_monotonic() {
        let c = FakeClock::new(UnixMillis(1_000));
        let start = c.now();
        c.advance(Duration::from_secs(60));
        c.set_wall(UnixMillis(0)); // user moves the clock back
        let end = c.now();
        assert_eq!(
            end.mono.saturating_since(start.mono),
            Duration::from_secs(60)
        );
        assert!(end.wall < start.wall);
    }
}
