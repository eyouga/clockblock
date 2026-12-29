//! Budgets that count videos
//! ([ADR 0047](../../../docs/adr/0047-budgets-by-number-of-videos.md)).
//!
//! A source says which video is in front, as a text of its own that means
//! nothing here. Each is counted once, and a budget counts at most one more
//! than its limit: that one is blocked.

use std::collections::BTreeSet;

use clockblock_model::localtime::VISIT;
use clockblock_model::rules::RuleSpec;
use clockblock_model::time::{MonotonicNanos, Timestamp};

use super::{Duration, Engine, WindowKey, counts_videos};
use crate::ports::Target;

/// A visit ends once its targets were out of sight for this long.
const AWAY: Duration = Duration::from_secs(2);
/// The same after its limit was passed. Otherwise the block itself would end
/// the visit, and open the next one.
const AWAY_AFTER_BLOCK: Duration = Duration::from_secs(5 * 60);
/// The most videos remembered for one budget, and the longest text for one.
const MAX_SEEN: usize = 5_000;
const MAX_TEXT: usize = 64;

#[derive(Debug)]
pub(super) struct Seen {
    videos: BTreeSet<String>,
    /// When the budget's targets were last in front.
    here: MonotonicNanos,
}

impl Engine {
    /// The budgets that count the videos of any of `targets`: their counters
    /// and limits.
    fn video_budgets<'a>(
        &self,
        now: Timestamp,
        targets: impl Iterator<Item = &'a Target>,
    ) -> BTreeSet<(WindowKey, u32)> {
        self.with_ctx(now, |rs, ctx| {
            targets
                .flat_map(|t| rs.counting_videos(t))
                .filter_map(|r| {
                    let RuleSpec::Budget(b) = &r.def.spec else {
                        return None;
                    };
                    Some(((r.counter(), rs.count_window(r, ctx)?), b.limit.videos()?))
                })
                .collect()
        })
    }

    /// Counts the videos in front that are new to a budget.
    pub(super) fn count_videos(&mut self, now: Timestamp, videos: Vec<(Target, String)>) {
        for (target, video) in videos {
            if video.is_empty() || video.len() > MAX_TEXT {
                continue;
            }
            for (k, limit) in self.video_budgets(now, std::iter::once(&target)) {
                if !self.videos.contains_key(&k) {
                    // Another day's of the same budget is over.
                    self.videos.retain(|o, _| o.0 != k.0);
                }
                let seen = self.videos.entry(k).or_insert_with(|| Seen {
                    videos: BTreeSet::new(),
                    here: now.mono,
                });
                seen.here = now.mono;
                if seen.videos.len() >= MAX_SEEN {
                    seen.videos.clear();
                }
                if !seen.videos.insert(video.clone()) {
                    continue;
                }
                let u = self.usage.entry(k).or_default();
                if u.used() <= Duration::from_millis(u64::from(limit)) {
                    u.own.used += Duration::from_millis(1);
                    if k.1 != VISIT {
                        self.dirty.insert(k);
                    }
                }
            }
        }
    }

    /// Ends the visits whose targets were left a while ago.
    pub(super) fn end_visits(&mut self, now: Timestamp) {
        if !self.videos.keys().any(|k| k.1 == VISIT) {
            return;
        }
        let active = self.active_targets(now);
        let limits: BTreeSet<(WindowKey, u32)> = self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter(|r| r.def.enabled && counts_videos(r))
                .filter_map(|r| match &r.def.spec {
                    RuleSpec::Budget(b) => {
                        Some(((r.counter(), rs.count_window(r, ctx)?), b.limit.videos()?))
                    }
                    _ => None,
                })
                .collect()
        });
        let here = self.video_budgets(now, active.iter());
        for b in &here {
            if let Some(s) = self.videos.get_mut(&b.0) {
                s.here = now.mono;
            }
        }
        let over: Vec<WindowKey> = self
            .videos
            .iter()
            .filter(|(k, _)| k.1 == VISIT)
            .filter(|(k, s)| {
                let used = self.usage.get(k).map(|u| u.used()).unwrap_or_default();
                let limit = limits.iter().find(|(l, _)| l == *k).map(|(_, n)| *n);
                let wait = match limit {
                    Some(n) if used > Duration::from_millis(u64::from(n)) => AWAY_AFTER_BLOCK,
                    Some(_) => AWAY,
                    None => Duration::ZERO, // The rule is gone.
                };
                now.mono.saturating_since(s.here) >= wait
            })
            .map(|(k, _)| *k)
            .collect();
        for k in over {
            self.videos.remove(&k);
            self.usage.remove(&k);
        }
    }
}
