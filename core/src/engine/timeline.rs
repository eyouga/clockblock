//! Detail: what was in front, from when to when, and the timeline made of
//! it ([ADR 0043](../../../docs/adr/0043-history.md)).
//!
//! History only: nothing here feeds budgets or rules.

use std::collections::HashSet;

use clockblock_model::history::{Forget, Keep, LONGEST_MS, TITLE_CHARS, URL_CHARS};
use uuid::Uuid;

use super::*;
use crate::store::{LogNo, StretchRow, THIS};

/// Shorter than this is flicking past: not kept, and what surrounds it is
/// one stretch. The two follow from one number, so stretches of one source
/// never overlap.
const SHORTEST_MS: i64 = 1000;
/// Shown as one block when the same thing comes back within this.
const JOIN_MS: i64 = 120_000;
/// How long a shortened limit waits before it deletes.
const GRACE_MS: i64 = 86_400_000;
const PRUNE_EVERY_MS: i64 = 86_400_000;
/// Sites whose whole address is kept, at most.
const FULL_SITES: usize = 200;
/// Titles listed for one block of the timeline.
const LINES: usize = 50;
const NAME_CHARS: usize = 100;

const KEEP: &str = "detail_keep";
const TITLES: &str = "detail_titles";
const FULL: &str = "detail_full_addresses";
const PRUNE_AT: &str = "detail_prune_at";

/// What a source shows: a target, and what its window or tab says.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Shown {
    #[serde(flatten)]
    pub target: Target,
    /// What this device calls the app, for the account's others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Which video it is, as the source tells them apart: another one, another
    /// text. Only to count them (ADR 0047), never kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
}

impl From<Target> for Shown {
    fn from(target: Target) -> Self {
        Shown {
            target,
            name: None,
            title: None,
            url: None,
            video: None,
        }
    }
}

/// "(3) Inbox", "⠙ Building" → "Inbox", "Building": counters and spinners in
/// front change all the time and say nothing.
fn clean_title(title: &str) -> Option<String> {
    let spaced: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut t = spaced.trim();
    loop {
        let rest = t.trim_start_matches(|c: char| {
            matches!(
                c,
                '\u{2800}'
                    ..='\u{28FF}'
                        | '✳'
                        | '✶'
                        | '✻'
                        | '✽'
                        | '✢'
                        | '·'
                        | '●'
                        | '•'
                        | '◐'
                        | '◓'
                        | '◑'
                        | '◒'
            )
        });
        let rest = counter(rest).unwrap_or(rest).trim_start();
        // A title that is nothing but these is kept as it is.
        if rest.is_empty() || rest.len() == t.len() {
            break;
        }
        t = rest;
    }
    (!t.is_empty()).then(|| t.chars().take(TITLE_CHARS).collect())
}

/// What follows "(3) ", "[12] " or "(99+) ".
fn counter(t: &str) -> Option<&str> {
    let (inside, rest) = t
        .strip_prefix('(')
        .and_then(|r| r.split_once(')'))
        .or_else(|| t.strip_prefix('[').and_then(|r| r.split_once(']')))?;
    let digits = inside.trim_end_matches('+');
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && rest.starts_with(' '))
        .then_some(rest)
}

/// The address without user name and, unless `full`, without query and
/// fragment, where tokens and searches live; `None` if it isn't a web page's.
fn clean_url(url: &str, full: bool) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") || rest.chars().any(char::is_control) {
        return None;
    }
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let tail = match tail.find(['?', '#']) {
        Some(end) if !full => &tail[..end],
        _ => tail,
    };
    let host = authority.rsplit('@').next().unwrap_or(authority);
    if host.is_empty() {
        return None;
    }
    let url = format!("{scheme}://{}{tail}", host.to_ascii_lowercase());
    Some(url.chars().take(URL_CHARS).collect())
}

/// A page that is loading has its address for a title, with the query and
/// all: "example.org/search?q=…".
fn is_address(title: &str, url: Option<&str>) -> bool {
    let title = title.trim().to_ascii_lowercase();
    if title.starts_with("http://") || title.starts_with("https://") {
        return true;
    }
    let bare = |s: &str| s.strip_prefix("www.").unwrap_or(s).to_owned();
    let Some(url) = url.and_then(|u| clean_url(u, false)) else {
        return false;
    };
    let site = normalize_site(&url);
    bare(&title)
        .strip_prefix(&bare(split_site(&site).0))
        .is_some_and(|rest| rest.starts_with(['/', '?', '#', ':']))
}

#[derive(Debug)]
struct Open {
    /// Its row, once written.
    id: Option<i64>,
    row: StretchRow,
    name: Option<String>,
    unwritten: bool,
}

impl Open {
    fn worth_keeping(&self) -> bool {
        self.row.end_ms - self.row.start_ms >= SHORTEST_MS
    }
}

/// Turns what sources show into stretches.
#[derive(Debug)]
pub(super) struct Recorder {
    /// Still going, or ended less than [`SHORTEST_MS`] ago.
    open: Vec<Open>,
    /// Ended, not yet written.
    closed: Vec<Open>,
    keep: Keep,
    titles: bool,
    /// Sites whose address is kept whole.
    full: Vec<String>,
    /// Nothing is deleted before this: the grace of a shortened limit.
    prune_at: i64,
    pruned_ms: Option<i64>,
}

impl Recorder {
    pub(super) fn load(store: &Store) -> Result<Self> {
        Ok(Recorder {
            open: Vec::new(),
            closed: Vec::new(),
            keep: store
                .meta(KEEP)?
                .and_then(|k| k.parse().ok())
                .unwrap_or(DEFAULT_KEEP),
            titles: store.meta(TITLES)?.as_deref() != Some("0"),
            full: store
                .meta(FULL)?
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default(),
            prune_at: store
                .meta(PRUNE_AT)?
                .and_then(|p| p.parse().ok())
                .unwrap_or(0),
            pruned_ms: None,
        })
    }

    /// What may be kept of what a source shows.
    pub(super) fn cleaned(&self, s: Shown, browsers: &[String]) -> Shown {
        let title_allowed = self.titles
            && match &s.target {
                // Can't be told from a private window's.
                Target::App { platform_id } => {
                    !browsers.iter().any(|b| b.eq_ignore_ascii_case(platform_id))
                }
                Target::Domain { .. } => true,
            }
            && !s
                .title
                .as_deref()
                .is_some_and(|t| is_address(t, s.url.as_deref()));
        Shown {
            title: s
                .title
                .filter(|_| title_allowed)
                .and_then(|t| clean_title(&t)),
            url: s.url.filter(|_| self.titles).and_then(|u| self.address(&u)),
            video: None,
            name: s
                .name
                .map(|n| n.trim().chars().take(NAME_CHARS).collect::<String>())
                // A source that doesn't know a name may repeat the id.
                .filter(|n| {
                    matches!(&s.target, Target::App { platform_id } if n != platform_id)
                        && !n.is_empty()
                }),
            target: s.target,
        }
    }

    fn address(&self, url: &str) -> Option<String> {
        let full = self.full.iter().any(|s| category::domain_matches(s, url));
        clean_url(url, full)
    }

    /// `shown` was in front of `source` from `from` to `to`.
    pub(super) fn see(&mut self, source: &str, shown: &Shown, from: i64, to: i64, offset: i32) {
        if self.keep == Keep::Off {
            return;
        }
        let going = self.open.iter_mut().find(|o| {
            let r = &o.row;
            r.source == source
                && r.target == shown.target
                && r.title == shown.title
                && r.url == shown.url
                && from >= r.start_ms
                && from - r.end_ms < SHORTEST_MS
                && to - r.start_ms <= LONGEST_MS
        });
        match going {
            Some(o) if to > o.row.end_ms => {
                o.row.end_ms = to;
                o.unwritten = true;
            }
            Some(_) => {}
            None => self.open.push(Open {
                id: None,
                name: shown.name.clone(),
                row: StretchRow {
                    log: THIS,
                    source: source.to_owned(),
                    start_ms: from,
                    end_ms: to,
                    offset_secs: offset,
                    target: shown.target.clone(),
                    title: shown.title.clone(),
                    url: shown.url.clone(),
                },
                unwritten: true,
            }),
        }
    }

    /// Ends what has not been seen for a moment.
    pub(super) fn settle(&mut self, now: i64) {
        let ended = |o: &Open| now - o.row.end_ms >= SHORTEST_MS || now < o.row.start_ms;
        let (ended, open) = std::mem::take(&mut self.open)
            .into_iter()
            .partition::<Vec<_>, _>(ended);
        self.open = open;
        self.closed
            .extend(ended.into_iter().filter(Open::worth_keeping));
    }

    /// Writes what is new.
    fn write(&mut self, store: &mut Store) -> Result<()> {
        let mut due: Vec<&mut Open> = self
            .closed
            .iter_mut()
            .chain(&mut self.open)
            .filter(|o| o.unwritten && o.worth_keeping())
            .collect();
        if !due.is_empty() {
            let ids = store.transaction(|s| {
                due.iter()
                    .map(|o| match o.id {
                        Some(id) => s.extend_stretch(id, o.row.end_ms).map(|()| id),
                        None => {
                            if let (Target::App { platform_id }, Some(name)) =
                                (&o.row.target, &o.name)
                            {
                                s.put_app_name(platform_id, name)?;
                            }
                            s.add_stretch(&o.row)
                        }
                    })
                    .collect::<rusqlite::Result<Vec<i64>>>()
            })?;
            for (o, id) in due.iter_mut().zip(ids) {
                o.id = Some(id);
                o.unwritten = false;
            }
        }
        self.closed.clear();
        Ok(())
    }

    pub(super) fn keep(&self) -> Keep {
        self.keep
    }

    /// What goes on becomes a new stretch.
    pub(super) fn close(&mut self) {
        self.open.clear();
    }

    /// Deletes what is over the limit, once a day and once a shortened
    /// limit's grace is over. Returns whether it was time to.
    fn prune(&mut self, store: &mut Store, now: i64) -> Result<bool> {
        let due = self
            .pruned_ms
            .is_none_or(|last| now - last >= PRUNE_EVERY_MS || last < self.prune_at || now < last);
        if now < self.prune_at || !due {
            return Ok(false);
        }
        if let Some(cutoff) = self.keep.cutoff_ms(now) {
            store.transaction(|s| s.prune_stretches(cutoff, false))?;
        }
        self.pruned_ms = Some(now);
        Ok(true)
    }
}

/// A year on each device; the server keeps what the user chooses there.
const DEFAULT_KEEP: Keep = Keep::Days(365);

/// What is kept on this device ([`Engine::timeline_settings`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TimelineSettings {
    pub keep: Keep,
    /// Titles and addresses are recorded.
    pub titles: bool,
    /// Sites whose address keeps what follows `?` and `#`: which video, not
    /// just that it was one.
    pub full_addresses: Vec<String>,
    /// Stretches kept, of every device, and when the first began.
    pub stretches: u64,
    pub since_ms: Option<i64>,
    /// What a shortened limit is about to delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletes: Option<Deletes>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Deletes {
    pub at_ms: i64,
    pub stretches: u64,
}

/// What to change ([`Engine::set_timeline`]); `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineChange {
    pub keep: Option<Keep>,
    pub titles: Option<bool>,
    pub full_addresses: Option<Vec<String>>,
}

/// `https://www.YouTube.com/` → `www.youtube.com`; refuses what isn't a site,
/// so that a slip doesn't quietly match nothing.
fn clean_sites(sites: &[String]) -> Result<Vec<String>> {
    let clean: BTreeSet<String> = sites
        .iter()
        .map(|s| {
            let site = normalize_site(s);
            let host = split_site(&site).0;
            if host.contains('.') && !site.contains(char::is_whitespace) {
                Ok(site)
            } else {
                Err(EngineError::Timeline(format!("`{s}` is not a website")))
            }
        })
        .collect::<Result<_>>()?;
    if clean.len() > FULL_SITES {
        return Err(EngineError::Timeline(format!(
            "at most {FULL_SITES} sites can keep their whole address"
        )));
    }
    Ok(clean.into_iter().collect())
}

/// Which devices something is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Whose {
    #[default]
    All,
    This,
    /// Another one, by its log.
    Other(Uuid),
}

impl std::str::FromStr for Whose {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "all" => Ok(Whose::All),
            "this" => Ok(Whose::This),
            id => id
                .parse()
                .map(Whose::Other)
                .map_err(|_| format!("`{id}` is not all, this or a device's id")),
        }
    }
}

/// What to delete ([`Engine::delete_timeline`]): everything, or less.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deletion {
    pub whose: Whose,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub target: Option<Target>,
    /// Keep what was in front and when, without titles and addresses.
    pub titles_only: bool,
}

/// One day, as blocks ([`Engine::timeline`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Timeline {
    pub today: i32,
    pub day: i32,
    pub date: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// The first day there is detail of.
    pub first_day: Option<i32>,
    /// Every device there is history of, this one first.
    pub devices: Vec<TimelineDevice>,
    /// Time with something in front, each moment once.
    pub secs: u64,
    pub blocks: Vec<Block>,
    /// Left out for being shorter than asked.
    pub short_blocks: usize,
    pub short_secs: u64,
    /// What the devices call the apps in `blocks`.
    pub names: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TimelineDevice {
    /// `this`, or the id of its log.
    pub id: String,
    pub name: String,
    pub platform: String,
    /// Its time that day.
    pub secs: u64,
}

/// Time on one app or site, with short breaks in it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Block {
    /// Its id among [`Timeline::devices`].
    pub device: String,
    pub source: String,
    pub target: Target,
    pub start_ms: i64,
    pub end_ms: i64,
    /// Without the breaks.
    pub secs: u64,
    /// A browser whose sites tell the same time in more detail.
    pub covered: bool,
    /// Titles and addresses, most time first.
    pub lines: Vec<Line>,
    /// How many more there were.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Line {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub secs: u64,
}

type Text = (Option<String>, Option<String>);

/// A block being put together.
struct Draft {
    log: LogNo,
    source: String,
    target: Target,
    start: i64,
    end: i64,
    ms: i64,
    texts: Vec<(Text, i64)>,
}

impl Draft {
    fn of(r: StretchRow) -> Self {
        let ms = r.end_ms - r.start_ms;
        Draft {
            log: r.log,
            source: r.source,
            target: r.target,
            start: r.start_ms,
            end: r.end_ms,
            ms,
            texts: vec![((r.title, r.url), ms)],
        }
    }

    fn absorb(&mut self, b: Draft) {
        self.end = self.end.max(b.end);
        self.ms += b.ms;
        for (text, ms) in b.texts {
            match self.texts.iter_mut().find(|(t, _)| *t == text) {
                Some((_, sum)) => *sum += ms,
                None => self.texts.push((text, ms)),
            }
        }
    }

    fn finish(self, device: String, covered: bool) -> Block {
        let mut lines: Vec<Line> = self
            .texts
            .into_iter()
            .filter(|((title, url), _)| title.is_some() || url.is_some())
            .map(|((title, url), ms)| Line {
                title,
                url,
                secs: secs_between(0, ms),
            })
            .collect();
        lines.sort_by_key(|l| std::cmp::Reverse(l.secs));
        let more = lines.len().saturating_sub(LINES);
        lines.truncate(LINES);
        Block {
            device,
            source: self.source,
            target: self.target,
            start_ms: self.start,
            end_ms: self.end,
            secs: secs_between(0, self.ms),
            covered,
            lines,
            more,
        }
    }
}

/// One block for the same thing in a row on one source of a device.
fn join(drafts: Vec<Draft>) -> Vec<Draft> {
    let mut out: Vec<Draft> = Vec::new();
    for d in drafts {
        match out
            .iter_mut()
            .rev()
            .find(|o| o.log == d.log && o.source == d.source)
        {
            Some(o) if o.target == d.target && d.start - o.end <= JOIN_MS => o.absorb(d),
            _ => out.push(d),
        }
    }
    out
}

/// Time covered by any of `spans`, each moment once; sorted by start.
fn union_ms(spans: impl Iterator<Item = (i64, i64)>) -> i64 {
    let (mut total, mut until) = (0, i64::MIN);
    for (start, end) in spans {
        total += (end - start.max(until)).max(0);
        until = until.max(end);
    }
    total
}

impl Engine {
    /// Whether sources should send titles and addresses.
    pub fn wants_titles(&self) -> bool {
        self.recorder.titles && self.recorder.keep != Keep::Off
    }

    /// Sites of which sources should send the whole address.
    pub fn full_addresses(&self) -> &[String] {
        &self.recorder.full
    }

    /// Records what was in front during the last `elapsed`.
    pub(super) fn record(&mut self, now: Timestamp, elapsed: Duration) {
        let at = self.sync_clock.server_ms(now);
        let from = at - elapsed.as_millis() as i64;
        let offset = (self.offset)(now.wall);
        for (name, s) in &self.sources {
            if !self.alive(s, now.mono) || !s.state.counts() {
                continue;
            }
            for shown in &s.shown {
                self.recorder.see(name, shown, from, at, offset);
            }
        }
        self.recorder.settle(at);
    }

    /// Writes detail to disk, and drops what is over the limit.
    pub(super) fn flush_detail(&mut self) -> Result<()> {
        let now = self.sync_clock.server_ms(self.clock.now());
        self.recorder.write(&mut self.store)?;
        if self.recorder.prune(&mut self.store, now)? {
            self.prune_history()?;
        }
        Ok(())
    }

    pub fn timeline_settings(&self) -> Result<TimelineSettings> {
        let now = self.sync_clock.server_ms(self.clock.now());
        let r = &self.recorder;
        let over = match r.keep.cutoff_ms(now) {
            Some(cutoff) if now < r.prune_at => self.store.stretches_before(cutoff)?,
            _ => 0,
        };
        Ok(TimelineSettings {
            keep: r.keep,
            titles: r.titles,
            full_addresses: r.full.clone(),
            stretches: self.store.count_stretches()?,
            since_ms: self.store.first_stretch(None)?,
            deletes: (over > 0).then_some(Deletes {
                at_ms: r.prune_at,
                stretches: over,
            }),
        })
    }

    /// Changes what is kept on this device. A shorter limit deletes a day
    /// later, so it can be put back.
    pub fn set_timeline(&mut self, change: TimelineChange) -> Result<()> {
        let full = match &change.full_addresses {
            Some(sites) => clean_sites(sites)?,
            None => self.recorder.full.clone(),
        };
        self.flush()?;
        let now = self.clock.now();
        let at = self.sync_clock.server_ms(now);
        let r = &mut self.recorder;
        let new_keep = change.keep.unwrap_or(r.keep);
        let new_titles = change.titles.unwrap_or(r.titles);
        if (new_keep, new_titles, &full) == (r.keep, r.titles, &r.full) {
            return Ok(());
        }
        let prune_at = if new_keep < r.keep {
            at + GRACE_MS
        } else {
            r.prune_at
        };
        self.store.transaction(|s| {
            s.set_meta(KEEP, &new_keep.to_string())?;
            s.set_meta(TITLES, if new_titles { "1" } else { "0" })?;
            s.set_meta(FULL, &json(&full))?;
            s.set_meta(PRUNE_AT, &prune_at.to_string())?;
            s.audit(
                now.wall.0,
                "timeline_settings",
                &serde_json::json!({
                    "keep": new_keep,
                    "titles": new_titles,
                    "full_addresses": full,
                }),
            )
        })?;
        let longer = new_keep > r.keep;
        r.keep = new_keep;
        r.titles = new_titles;
        r.full = full;
        r.prune_at = prune_at;
        r.open.clear();
        // What is in front now follows at once, not with the next report.
        for shown in self.sources.values_mut().flat_map(|s| &mut s.shown) {
            shown.title = shown.title.take().filter(|_| new_titles);
            let url = shown.url.take().filter(|_| new_titles);
            shown.url = url.and_then(|u| r.address(&u));
        }
        if longer {
            self.history_from_start()?;
        }
        Ok(())
    }

    /// Deletes detail here, and on the server and the account's other
    /// devices if they have it. Screen time goes down with it; budgets and
    /// the time they counted stay.
    pub fn delete_timeline(&mut self, what: &Deletion) -> Result<u64> {
        self.flush()?;
        self.recorder.close();
        let now = self.clock.now().wall.0;
        let own = self.own_log()?;
        let f = Forget {
            id: Uuid::new_v4(),
            log: match what.whose {
                // On its own, it speaks for itself only.
                Whose::All if self.enrolled()? => None,
                Whose::All | Whose::This => Some(own),
                Whose::Other(log) => Some(log),
            },
            from_ms: what.from_ms.unwrap_or(i64::MIN),
            to_ms: what.to_ms.unwrap_or(i64::MAX),
            target: what.target.clone(),
            titles_only: what.titles_only,
        };
        let n = self.store.transaction(|s| {
            let n = s.forget(&f, own)?;
            // That something was deleted, not what.
            s.audit(
                now,
                "timeline_deleted",
                &serde_json::json!({ "stretches": n, "titles_only": what.titles_only }),
            )?;
            Ok(n)
        })?;
        self.tell_deleted(&f)?;
        self.store.checkpoint()?;
        Ok(n)
    }

    /// When a logical day begins.
    pub fn day_start_ms(&self, day: i32) -> i64 {
        let local = i64::from(day) * 86_400 + i64::from(self.settings.day_start.secs());
        // The offset depends on the time looked for: once more settles it.
        (0..2).fold(local * 1000, |utc, _| {
            (local - i64::from((self.offset)(UnixMillis(utc)))) * 1000
        })
    }

    /// One logical day of this device, another or all of them, as blocks of
    /// at least `min_secs`.
    pub fn timeline(&mut self, day: i32, min_secs: u64, whose: Whose) -> Result<Timeline> {
        self.flush()?;
        let (start, end) = (self.day_start_ms(day), self.day_start_ms(day + 1));
        let mut rows = self.store.stretches(start, end)?;
        for r in &mut rows {
            r.start_ms = r.start_ms.max(start);
            r.end_ms = r.end_ms.min(end);
        }
        let log = self.log_of(whose)?;
        let time = |log: Option<LogNo>| {
            let rows = rows.iter().filter(|r| log.is_none_or(|l| l == r.log));
            secs_between(0, union_ms(rows.map(|r| (r.start_ms, r.end_ms))))
        };
        let devices = self.devices(|log| time(Some(log)))?;
        let ids: HashMap<LogNo, String> = std::iter::once(THIS)
            .chain(self.store.logs()?.iter().map(|(no, _)| *no))
            .zip(devices.iter().map(|d| d.id.clone()))
            .collect();
        let secs = time(log);
        rows.retain(|r| log.is_none_or(|l| l == r.log));
        let sites: Vec<(LogNo, i64, i64)> = rows
            .iter()
            .filter(|r| matches!(r.target, Target::Domain { .. }))
            .map(|r| (r.log, r.start_ms, r.end_ms))
            .collect();
        let (long, short): (Vec<_>, Vec<_>) = join(rows.into_iter().map(Draft::of).collect())
            .into_iter()
            .partition(|d| secs_between(0, d.ms) >= min_secs);
        let blocks: Vec<Block> = join(long)
            .into_iter()
            .map(|d| {
                let covered = self.is_browser(&d.target) && {
                    let inside = sites
                        .iter()
                        .filter(|(log, ..)| *log == d.log)
                        .map(|(_, s, e)| (*s.max(&d.start), *e.min(&d.end)))
                        .filter(|(s, e)| e > s);
                    union_ms(inside) * 2 >= d.ms
                };
                let device = ids.get(&d.log).cloned().unwrap_or_default();
                d.finish(device, covered)
            })
            .collect();
        let names = self.names_of(blocks.iter().map(|b| &b.target))?;
        Ok(Timeline {
            today: self.today(),
            day,
            date: iso_date(day),
            start_ms: start,
            end_ms: end,
            first_day: self.first_day(log)?,
            devices,
            secs,
            blocks,
            short_blocks: short.len(),
            short_secs: short.iter().map(|d| secs_between(0, d.ms)).sum(),
            names,
        })
    }

    /// This device's log, another's, or `None` for all of them.
    pub(super) fn log_of(&self, whose: Whose) -> Result<Option<LogNo>> {
        Ok(match whose {
            Whose::All => None,
            Whose::This => Some(THIS),
            Whose::Other(id) => {
                let logs = self.store.logs()?;
                let known = logs.iter().find(|(_, l)| l.log == id);
                let unknown = || EngineError::NotFound("no such device in the timeline".into());
                Some(known.ok_or_else(unknown)?.0)
            }
        })
    }

    /// Every device there is history of, this one first, with its time.
    pub(super) fn devices(&self, secs: impl Fn(LogNo) -> u64) -> Result<Vec<TimelineDevice>> {
        let this = TimelineDevice {
            id: "this".into(),
            name: match self.device_name()? {
                Some(name) => name,
                None => "This device".into(),
            },
            platform: std::env::consts::OS.into(),
            secs: secs(THIS),
        };
        let logs = self.store.logs()?;
        let others = logs.into_iter().map(|(no, l)| TimelineDevice {
            id: l.log.to_string(),
            name: l.name,
            platform: l.platform,
            secs: secs(no),
        });
        Ok(std::iter::once(this).chain(others).collect())
    }

    /// The first day there is something of.
    pub(super) fn first_day(&self, log: Option<LogNo>) -> Result<Option<i32>> {
        Ok(self.store.first_stretch(log)?.map(|ms| self.day_at(ms)))
    }

    /// What the devices call these apps.
    pub(super) fn names_of<'a>(
        &self,
        targets: impl Iterator<Item = &'a Target>,
    ) -> Result<BTreeMap<String, String>> {
        let shown: HashSet<&str> = targets
            .filter_map(|t| match t {
                Target::App { platform_id } => Some(platform_id.as_str()),
                Target::Domain { .. } => None,
            })
            .collect();
        let mut names = self.store.app_names()?;
        names.retain(|id, _| shown.contains(id.as_str()));
        Ok(names)
    }

    pub(super) fn is_browser(&self, t: &Target) -> bool {
        match t {
            Target::App { platform_id } => self
                .settings
                .browsers
                .iter()
                .any(|b| b.eq_ignore_ascii_case(platform_id)),
            Target::Domain { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests;
