//! Screen time, worked out from the stretches
//! ([ADR 0043](../../../docs/adr/0043-history.md)).

use std::collections::hash_map::Entry;
use std::hash::Hash;

use clockblock_model::history::{Keep, What};
use clockblock_model::usage::Spans;

use super::timeline::{Whose, spans_of};
use super::*;
use crate::store::{LogNo, Span};

/// A local clock hour, or the part of one that is in the day.
#[derive(Debug, Clone, Copy)]
struct Slot {
    start: i64,
    end: i64,
    day: i32,
    hour: u8,
}

/// Time covered, each moment once, by what is added in the order it starts.
#[derive(Clone, Copy)]
struct Lane {
    ms: i64,
    until: i64,
}

impl Lane {
    const EMPTY: Lane = Lane {
        ms: 0,
        until: i64::MIN,
    };

    fn add(&mut self, start: i64, end: i64) {
        self.ms += (end - start.max(self.until)).max(0);
        self.until = self.until.max(end);
    }
}

/// Adds up `spans` hour by hour: `keys` says what the span at an index
/// counts for, `add` gets the time of each in each slot.
fn tally<K: Copy + Eq + Hash>(
    slots: &[Slot],
    spans: &[Span],
    mut keys: impl FnMut(usize, &mut Vec<K>),
    mut add: impl FnMut(K, &Slot, i64),
) {
    let mut parts: Vec<(usize, i64, i64, usize)> = Vec::with_capacity(spans.len());
    for (i, s) in spans.iter().enumerate() {
        let first = slots.partition_point(|slot| slot.end <= s.start);
        for (n, slot) in slots.iter().enumerate().skip(first) {
            if slot.start >= s.end {
                break;
            }
            parts.push((n, s.start.max(slot.start), s.end.min(slot.end), i));
        }
    }
    parts.sort_by_key(|(n, start, ..)| (*n, *start));
    let mut lanes: HashMap<K, Lane> = HashMap::new();
    let mut for_span = Vec::new();
    for hour in parts.chunk_by(|a, b| a.0 == b.0) {
        for (_, start, end, i) in hour {
            for_span.clear();
            keys(*i, &mut for_span);
            for k in &for_span {
                lanes.entry(*k).or_insert(Lane::EMPTY).add(*start, *end);
            }
        }
        for (k, l) in lanes.drain() {
            add(k, &slots[hour[0].0], l.ms);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Total,
    Device(LogNo),
    Target(usize),
    Category(usize),
    Unsorted,
}

impl Engine {
    /// The hours of days `from..=to`.
    fn slots(&self, from: i32, to: i32) -> Vec<Slot> {
        let mut slots = Vec::new();
        for day in from..=to {
            let (mut at, end) = (self.day_start_ms(day), self.day_start_ms(day + 1));
            while at < end {
                let local = at / 1000 + i64::from((self.offset)(UnixMillis(at)));
                let next = (at + (3600 - local.rem_euclid(3600)) * 1000).min(end);
                slots.push(Slot {
                    start: at,
                    end: next,
                    day,
                    hour: (local.rem_euclid(86_400) / 3600) as u8,
                });
                at = next;
            }
        }
        slots
    }

    /// Screen time of days `from..=to` (logical days) of this device,
    /// another or all of them, with apps, sites and categories sorted by
    /// time. Categories are worked out from the targets' time, so a new
    /// category shows past time too. What has none is unsorted, but for a
    /// browser on a device that records its sites: those are what to sort.
    pub fn screen_time(&mut self, from: i32, to: i32, whose: Whose) -> Result<ScreenTime> {
        self.flush()?;
        let log = self.log_of(whose)?;
        let slots = self.slots(from, to);
        let rows = match (slots.first(), slots.last()) {
            (Some(first), Some(last)) => self.store.spans(first.start, last.end)?,
            _ => Vec::new(),
        };
        let away = self.recorder.absences(rows.iter().map(|(s, w)| (*s, w)));
        let absent = spans_of(&away);
        let nobody = Spans::default();
        let mut numbers: HashMap<Target, usize> = HashMap::new();
        let mut spans = Vec::with_capacity(rows.len());
        let mut target_of = Vec::with_capacity(rows.len());
        for (span, what) in rows {
            let What::Front(target) = what else { continue };
            let next = numbers.len();
            let n = *numbers.entry(target).or_insert(next);
            let absent = absent.get(&span.log).unwrap_or(&nobody);
            for (start, end) in absent.outside(span.start, span.end) {
                target_of.push(n);
                spans.push(Span { start, end, ..span });
            }
        }
        let mut targets: Vec<(Target, i64)> =
            numbers.into_iter().map(|(t, n)| (t, n as i64)).collect();
        targets.sort_by_key(|(_, n)| *n);
        let all: Vec<&CategoryId> = self.ruleset.categories.keys().collect();
        let of_target: Vec<Vec<usize>> = targets
            .iter()
            .map(|(t, _)| {
                (0..all.len())
                    .filter(|c| category::matches(&self.ruleset.categories, all[*c], t))
                    .collect()
            })
            .collect();

        let mut with_sites = HashMap::new();
        let mut unsorted = Vec::with_capacity(spans.len());
        for (span, t) in spans.iter().zip(&target_of) {
            let sorted_by_site = self.is_browser(&targets[*t].0)
                && match with_sites.entry(span.log) {
                    Entry::Occupied(known) => *known.get(),
                    Entry::Vacant(new) => *new.insert(self.store.has_sites(span.log)?),
                };
            unsorted.push(of_target[*t].is_empty() && !sorted_by_site);
        }

        let mut days: BTreeMap<i32, i64> = (from..=to).map(|d| (d, 0)).collect();
        let mut hours = [0i64; 24];
        let mut devices: HashMap<LogNo, i64> = HashMap::new();
        let mut by_target = vec![0i64; targets.len()];
        let mut by_category = vec![0i64; all.len()];
        let mut target_unsorted = vec![false; targets.len()];
        let mut unsorted_ms = 0;
        tally(
            &slots,
            &spans,
            |i, keys| {
                keys.push(Key::Device(spans[i].log));
                if log.is_none_or(|l| l == spans[i].log) {
                    let t = target_of[i];
                    keys.extend([Key::Total, Key::Target(t)]);
                    keys.extend(of_target[t].iter().map(|c| Key::Category(*c)));
                    if unsorted[i] {
                        target_unsorted[t] = true;
                        keys.push(Key::Unsorted);
                    }
                }
            },
            |key, slot, ms| match key {
                Key::Total => {
                    *days.entry(slot.day).or_default() += ms;
                    hours[usize::from(slot.hour)] += ms;
                }
                Key::Device(log) => *devices.entry(log).or_default() += ms,
                Key::Target(t) => by_target[t] += ms,
                Key::Category(c) => by_category[c] += ms,
                Key::Unsorted => unsorted_ms += ms,
            },
        );

        let secs = |ms: i64| secs_between(0, ms);
        let mut items: Vec<TargetTime> = targets
            .into_iter()
            .zip(by_target)
            .zip(&of_target)
            .zip(target_unsorted)
            .map(|((((target, _), ms), categories), unsorted)| TargetTime {
                target,
                secs: secs(ms),
                categories: categories.iter().map(|c| all[*c].0.clone()).collect(),
                unsorted,
            })
            .filter(|t| t.secs > 0)
            .collect();
        items.sort_by(|a, b| b.secs.cmp(&a.secs).then(a.target.cmp(&b.target)));
        let (apps, domains): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|t| matches!(t.target, Target::App { .. }));
        let mut categories: Vec<CategoryTime> = all
            .iter()
            .zip(by_category)
            .map(|(id, ms)| CategoryTime {
                id: id.0.clone(),
                name: self.ruleset.categories[*id].name.clone(),
                secs: secs(ms),
            })
            .filter(|c| c.secs > 0)
            .collect();
        categories.sort_by(|a, b| b.secs.cmp(&a.secs).then(a.id.cmp(&b.id)));
        let names = self.names_of(apps.iter().map(|a| &a.target))?;
        Ok(ScreenTime {
            today: self.today(),
            from_day: from,
            to_day: to,
            first_day: self.first_day(log)?,
            recording: self.recorder.keep() != Keep::Off,
            devices: self.devices(|log| devices.get(&log).copied().map_or(0, secs))?,
            day_start_hour: self.settings.day_start.secs() / 3600,
            total_secs: secs(days.values().sum()),
            days: days
                .into_iter()
                .map(|(day, ms)| DayTime {
                    day,
                    date: iso_date(day),
                    secs: secs(ms),
                })
                .collect(),
            hours: hours.map(secs).to_vec(),
            apps,
            domains,
            categories,
            unsorted_secs: secs(unsorted_ms),
            names,
        })
    }
}

#[cfg(test)]
mod tests;
