//! Time counted toward a budget on several devices
//! ([budgets.md §2](../../docs/budgets.md#2-counters),
//! [ADR 0042](../../docs/adr/0042-combined-budgets.md)).
//!
//! Each device has a [`Counter`] per budget window: how long it counted, and
//! when. Counters merge in any order and any number of times;
//! [`combined`] adds up devices, counting time spent on several at once
//! once.

use std::time::Duration;

/// Spans this close together are stored as one: ticks are a second apart.
const JOIN_GAP_MS: i64 = 2_000;

/// The most spans one counter keeps ([`Spans::shrink`]).
pub const MAX_SPANS: usize = 1000;

/// Moments in time, as `[start, end)` in Unix milliseconds: sorted, not
/// empty, not overlapping. On the wire: `[[start, end], …]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Vec<(i64, i64)>", into = "Vec<(i64, i64)>")]
pub struct Spans(Vec<(i64, i64)>);

impl From<Vec<(i64, i64)>> for Spans {
    fn from(mut v: Vec<(i64, i64)>) -> Self {
        v.retain(|(s, e)| s < e);
        v.sort_unstable();
        let mut out: Vec<(i64, i64)> = Vec::with_capacity(v.len());
        for (s, e) in v {
            match out.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => out.push((s, e)),
            }
        }
        Self(out)
    }
}

impl From<Spans> for Vec<(i64, i64)> {
    fn from(s: Spans) -> Self {
        s.0
    }
}

impl Spans {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Adds `[start, end)`, joining it to the latest span when it follows
    /// closely.
    pub fn add(&mut self, start: i64, end: i64) {
        if start >= end {
            return;
        }
        match self.0.last_mut() {
            Some(last) if start >= last.0 && start <= last.1.saturating_add(JOIN_GAP_MS) => {
                last.1 = last.1.max(end);
            }
            Some(last) if start < last.0 => {
                // The clock went back.
                self.0.push((start, end));
                *self = Self::from(std::mem::take(&mut self.0));
            }
            _ => self.0.push((start, end)),
        }
    }

    /// What of `[start, end)` lies outside them.
    pub fn outside(&self, start: i64, end: i64) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        let mut at = start;
        let first = self.0.partition_point(|(_, e)| *e <= start);
        for (s, e) in self.0[first..].iter().take_while(|(s, _)| *s < end) {
            if *s > at {
                out.push((at, *s));
            }
            at = at.max(*e);
        }
        if at < end {
            out.push((at, end));
        }
        out
    }

    /// Everything in either.
    pub fn merge(&mut self, other: &Spans) {
        if other.is_empty() || self == other {
            return;
        }
        let mut all = std::mem::take(&mut self.0);
        all.extend_from_slice(&other.0);
        *self = Self::from(all);
    }

    pub fn total(&self) -> Duration {
        let ms = self
            .0
            .iter()
            .fold(0u64, |sum, (s, e)| sum.saturating_add(e.abs_diff(*s)));
        Duration::from_millis(ms)
    }

    /// Only what lies in `[from, to)`.
    pub fn clip(&mut self, from: i64, to: i64) {
        for (s, e) in &mut self.0 {
            *s = (*s).max(from);
            *e = (*e).min(to);
        }
        self.0.retain(|(s, e)| s < e);
    }

    /// At most `max` spans, by closing the smallest gaps.
    pub fn shrink(&mut self, max: usize) {
        let max = max.max(1);
        if self.0.len() <= max {
            return;
        }
        let mut gaps: Vec<(u64, usize)> = self
            .0
            .windows(2)
            .enumerate()
            .map(|(i, w)| (w[1].0.abs_diff(w[0].1), i + 1))
            .collect();
        gaps.sort_unstable();
        let mut close = vec![false; self.0.len()];
        for (_, i) in &gaps[..self.0.len() - max] {
            close[*i] = true;
        }
        let mut out: Vec<(i64, i64)> = Vec::with_capacity(max);
        for (i, span) in self.0.iter().enumerate() {
            match out.last_mut() {
                Some(last) if close[i] => last.1 = span.1,
                _ => out.push(*span),
            }
        }
        self.0 = out;
    }
}

/// One device's time toward one budget window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counter {
    pub used: Duration,
    /// When: tells what devices counted at the same time. May miss some of
    /// `used` (time counted before spans were kept).
    pub spans: Spans,
}

impl Counter {
    /// Counts `elapsed`, which ended at `end_ms`.
    pub fn count(&mut self, end_ms: i64, elapsed: Duration) {
        self.used += elapsed;
        self.spans
            .add(end_ms.saturating_sub(elapsed.as_millis() as i64), end_ms);
        // Leave room, so shrinking is rare.
        if self.spans.len() > MAX_SPANS {
            self.spans.shrink(MAX_SPANS * 9 / 10);
        }
    }

    /// Takes in another state of the same device's counter.
    pub fn merge(&mut self, other: &Counter) {
        self.used = self.used.max(other.used);
        self.spans.merge(&other.spans);
    }
}

/// The time several devices counted toward one window: their sum, less what
/// they counted at the same time. Never less than one device's time.
pub fn combined<'a>(devices: impl IntoIterator<Item = &'a Counter>) -> Duration {
    let (mut sum, mut most) = (Duration::ZERO, Duration::ZERO);
    let mut each = Duration::ZERO;
    let mut all = Vec::new();
    for c in devices {
        sum = sum.saturating_add(c.used);
        most = most.max(c.used);
        each = each.saturating_add(c.spans.total());
        all.extend_from_slice(&c.spans.0);
    }
    let overlap = each.saturating_sub(Spans::from(all).total());
    sum.saturating_sub(overlap).max(most)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const MIN: i64 = 60_000;

    fn spans(v: &[(i64, i64)]) -> Spans {
        Spans::from(v.to_vec())
    }

    /// Counted for as long as its spans.
    fn counter(v: &[(i64, i64)]) -> Counter {
        let spans = spans(v);
        Counter {
            used: spans.total(),
            spans,
        }
    }

    fn mins(n: u64) -> Duration {
        Duration::from_secs(n * 60)
    }

    #[test]
    fn devices_add_up_and_time_at_once_counts_once() {
        let mac = counter(&[(0, 40 * MIN)]);
        assert_eq!(combined([&mac]), mins(40));
        let after = counter(&[(40 * MIN, 60 * MIN)]);
        assert_eq!(combined([&mac, &after]), mins(60));
        // Ten of these minutes were on both.
        let during = counter(&[(30 * MIN, 50 * MIN)]);
        assert_eq!(combined([&mac, &during]), mins(50));
        assert_eq!(combined([&mac, &during, &after]), mins(60));
        assert_eq!(combined([]), Duration::ZERO);
    }

    #[test]
    fn a_clock_set_back_erases_nothing() {
        let mut phone = Counter::default();
        phone.count(10 * MIN, mins(10));
        // An hour back: the same ten minutes again.
        phone.count(10 * MIN, mins(10));
        assert_eq!(phone.used, mins(20));
        assert_eq!(phone.spans.total(), mins(10));
        assert_eq!(combined([&phone]), mins(20));
        let mac = counter(&[(20 * MIN, 25 * MIN)]);
        assert_eq!(combined([&phone, &mac]), mins(25));
    }

    #[test]
    fn time_without_spans_counts_in_full() {
        let old = Counter {
            used: mins(15),
            spans: Spans::default(),
        };
        let mac = counter(&[(0, 5 * MIN)]);
        assert_eq!(combined([&old, &mac]), mins(20));
    }

    #[test]
    fn counting_makes_one_span_per_sitting() {
        let mut c = Counter::default();
        for s in 1..=600 {
            c.count(s * 1000, Duration::from_secs(1));
        }
        assert_eq!(c.spans, spans(&[(0, 10 * MIN)]));
        c.count(20 * MIN, Duration::from_secs(5));
        assert_eq!(c.spans.len(), 2);
        assert_eq!(c.used, mins(10) + Duration::from_secs(5));
    }

    #[test]
    fn shrinking_closes_the_smallest_gaps() {
        let mut s = spans(&[(0, 10), (11, 20), (50, 60), (63, 70)]);
        s.shrink(2);
        assert_eq!(s, spans(&[(0, 20), (50, 70)]));
        let mut c = Counter::default();
        for i in 1..=5000 {
            c.count(i * 10_000, Duration::from_secs(1));
        }
        assert!(c.spans.len() <= MAX_SPANS);
        assert_eq!(c.used, Duration::from_secs(5000));
    }

    #[test]
    fn what_lies_outside() {
        let away = spans(&[(10, 20), (30, 40)]);
        assert_eq!(away.outside(0, 50), [(0, 10), (20, 30), (40, 50)]);
        assert_eq!(away.outside(12, 35), [(20, 30)]);
        assert_eq!(away.outside(12, 18), []);
        assert_eq!(away.outside(20, 30), [(20, 30)]);
        assert_eq!(Spans::default().outside(1, 2), [(1, 2)]);
    }

    #[test]
    fn hostile_spans_do_not_overflow() {
        let c = counter(&[(i64::MIN, i64::MAX)]);
        assert!(combined([&c, &c]) >= c.used);
        let mut s = spans(&[(i64::MIN, i64::MAX), (5, 1)]);
        s.clip(0, 10);
        assert_eq!(s, spans(&[(0, 10)]));
    }

    #[test]
    fn wire_format() {
        let s: Spans = serde_json::from_str("[[5,9],[1,3],[2,4]]").unwrap();
        assert_eq!(serde_json::to_string(&s).unwrap(), "[[1,4],[5,9]]");
    }

    fn any_counter() -> impl Strategy<Value = Counter> {
        (
            prop::collection::vec((0i64..500, 1i64..80), 0..12),
            0u64..200,
        )
            .prop_map(|(v, more)| {
                let spans = Spans::from(v.iter().map(|(s, l)| (*s, s + l)).collect::<Vec<_>>());
                Counter {
                    used: spans.total() + Duration::from_millis(more),
                    spans,
                }
            })
    }

    fn merged(a: &Counter, b: &Counter) -> Counter {
        let mut c = a.clone();
        c.merge(b);
        c
    }

    proptest! {
        #[test]
        fn merging_ignores_order_and_repeats(
            a in any_counter(), b in any_counter(), c in any_counter()
        ) {
            prop_assert_eq!(merged(&a, &b), merged(&b, &a));
            prop_assert_eq!(merged(&merged(&a, &b), &c), merged(&a, &merged(&b, &c)));
            prop_assert_eq!(merged(&a, &a), a.clone());
            prop_assert_eq!(merged(&merged(&a, &b), &b), merged(&a, &b));
        }

        #[test]
        fn combined_is_between_the_most_and_the_sum(
            v in prop::collection::vec(any_counter(), 1..5)
        ) {
            let t = combined(&v);
            prop_assert!(t >= v.iter().map(|c| c.used).max().unwrap());
            prop_assert!(t <= v.iter().map(|c| c.used).sum());
            let reversed: Vec<Counter> = v.iter().rev().cloned().collect();
            prop_assert_eq!(t, combined(&reversed));
        }

        /// The device adds its own later time to the last combined time it
        /// heard; hearing again never gives more than that back.
        #[test]
        fn own_time_after_an_answer_adds_in_full(
            a in any_counter(), b in any_counter(), more in 1i64..100
        ) {
            let before = combined([&a, &b]);
            let mut later = a.clone();
            later.used += Duration::from_millis(more as u64);
            later.spans.merge(&Spans::from(vec![(1000, 1000 + more)]));
            prop_assert_eq!(
                combined([&later, &b]),
                before + Duration::from_millis(more as u64)
            );
        }

        #[test]
        fn spans_match_a_bitmap(v in prop::collection::vec((0i64..300, 0i64..60), 0..20)) {
            let s = Spans::from(v.iter().map(|(s, l)| (*s, s + l)).collect::<Vec<_>>());
            let ms = (0..400).filter(|t| v.iter().any(|(s, l)| s <= t && *t < s + l)).count();
            prop_assert_eq!(s.total(), Duration::from_millis(ms as u64));
        }
    }
}
