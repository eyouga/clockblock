//! Sound that shows someone is there
//! ([ADR 0055](../../../docs/adr/0055-away-log.md)).
//!
//! A browser says which tabs play sound, the device which windows are on its
//! screens. Neither knows both: whether what plays can be seen is worked out
//! here. What is heard only, music in a tab behind others, says nothing.

use clockblock_model::time::Timestamp;

use super::{Engine, Shown, SourceKind};

/// Browsers and systems round positions differently, and shadows may count.
const NEAR: i64 = 10;
/// Windows looked at, from the front: nobody has more open at once.
const MOST_WINDOWS: usize = 100;

/// On the screens, from the top left of the main one, in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

impl Rect {
    fn near(&self, o: &Rect) -> bool {
        let close = |a: i64, b: i64| a.abs_diff(b) <= NEAR as u64;
        close(self.x, o.x) && close(self.y, o.y) && close(self.w, o.w) && close(self.h, o.h)
    }

    fn right(&self) -> i64 {
        self.x.saturating_add(self.w)
    }

    fn bottom(&self) -> i64 {
        self.y.saturating_add(self.h)
    }

    /// Whether the cell that begins at `x`, `y` is in it.
    fn has(&self, x: i64, y: i64) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
}

/// A tab that plays sound and isn't muted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Playing {
    #[serde(flatten)]
    pub shown: Shown,
    /// The one its window shows.
    #[serde(default)]
    pub active: bool,
    /// Its window is the one in use.
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub window: Option<Rect>,
}

impl From<Shown> for Playing {
    fn from(shown: Shown) -> Self {
        Playing {
            shown,
            active: false,
            focused: false,
            window: None,
        }
    }
}

/// What is on the screens, for [`Engine::wants_windows`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Screens {
    pub displays: Vec<Rect>,
    /// From front to back, but for what is no window to a person.
    pub windows: Vec<ScreenWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScreenWindow {
    #[serde(flatten)]
    pub at: Rect,
    /// Its app, if it is one that was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// It stays above the others: a picture-in-picture video.
    #[serde(default)]
    pub floating: bool,
}

/// A browser's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BrowserWindow {
    at: Rect,
    floating: bool,
    /// At least half of it.
    seen: bool,
}

impl Screens {
    pub(super) fn browsers(&self, browsers: &[String]) -> Vec<BrowserWindow> {
        let is_browser = |app: &str| browsers.iter().any(|b| b.eq_ignore_ascii_case(app));
        self.windows
            .iter()
            .take(MOST_WINDOWS)
            .enumerate()
            .filter(|(_, w)| w.app.as_deref().is_some_and(is_browser))
            .map(|(i, w)| BrowserWindow {
                at: w.at,
                floating: w.floating,
                seen: half_seen(&w.at, &self.displays, &self.windows[..i]),
            })
            .collect()
    }
}

/// Whether at least half of `window` is on a display with nothing above it.
fn half_seen(window: &Rect, displays: &[Rect], above: &[ScreenWindow]) -> bool {
    // Every edge of anything cuts the window into columns and rows: within a
    // cell nothing changes.
    let edges = |from: i64, to: i64, of: fn(&Rect) -> [i64; 2]| {
        let mut e: Vec<i64> = above
            .iter()
            .map(|w| &w.at)
            .chain(displays)
            .flat_map(of)
            .filter(|p| (from..to).contains(p))
            .chain([from, to])
            .collect();
        e.sort_unstable();
        e.dedup();
        e
    };
    let xs = edges(window.x, window.right(), |r| [r.x, r.right()]);
    let ys = edges(window.y, window.bottom(), |r| [r.y, r.bottom()]);
    let area = |w: i64, h: i64| i128::from(w) * i128::from(h);
    let mut seen = 0;
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            if displays.iter().any(|d| d.has(x[0], y[0]))
                && !above.iter().any(|w| w.at.has(x[0], y[0]))
            {
                seen += area(x[1] - x[0], y[1] - y[0]);
            }
        }
    }
    let whole = area(window.w, window.h);
    whole > 0 && seen * 2 >= whole
}

/// What plays where it can be seen.
#[derive(Debug, Default)]
pub(super) struct Seen<'a> {
    /// Someone is there.
    pub(super) someone: bool,
    /// The sites it is from, with their source.
    pub(super) sites: Vec<(&'a str, &'a Shown)>,
}

impl Engine {
    /// Apps of which the device should say where their windows are: the
    /// browsers, while one plays sound.
    pub fn wants_windows(&self) -> &[String] {
        let now = self.clock.now().mono;
        let playing = self
            .sources
            .values()
            .any(|s| self.alive(s, now) && !s.playing.is_empty());
        if playing {
            &self.settings.browsers
        } else {
            &[]
        }
    }

    pub(super) fn seen_playing(&self, now: Timestamp) -> Seen<'_> {
        let alive = || self.sources.iter().filter(|(_, s)| self.alive(s, now.mono));
        let tabs: Vec<(&str, &Playing)> = alive()
            .filter(|(_, s)| s.kind == SourceKind::Browser)
            .flat_map(|(name, s)| s.playing.iter().map(|p| (name.as_str(), p)))
            .collect();
        if tabs.is_empty() {
            return Seen::default();
        }
        let windows: Vec<&BrowserWindow> = alive().flat_map(|(_, s)| &s.windows).collect();
        let visible = |p: &Playing| {
            p.active
                && (p.focused
                    || p.window.is_some_and(|at| {
                        windows
                            .iter()
                            .any(|w| w.seen && !w.floating && w.at.near(&at))
                    }))
        };
        let mut sites: Vec<(&str, &Shown)> = tabs
            .iter()
            .filter(|(_, p)| visible(p))
            .map(|(name, p)| (*name, &p.shown))
            .collect();
        // A floating video doesn't say which tab it is from: only a single
        // one that plays leaves no doubt.
        let floating = windows.iter().any(|w| w.floating && w.seen);
        if let ([(name, p)], true, true) = (&tabs[..], floating, sites.is_empty()) {
            sites.push((name, &p.shown));
        }
        Seen {
            someone: floating || !sites.is_empty(),
            sites,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
        Rect { x, y, w, h }
    }

    const MAIN: Rect = rect(0, 0, 1000, 800);

    fn window(at: Rect, app: Option<&str>) -> ScreenWindow {
        ScreenWindow {
            at,
            app: app.map(str::to_owned),
            floating: false,
        }
    }

    fn seen(displays: &[Rect], window_at: Rect, above: &[Rect]) -> bool {
        let above: Vec<_> = above.iter().map(|r| window(*r, None)).collect();
        half_seen(&window_at, displays, &above)
    }

    #[test]
    fn half_of_a_window_is_enough() {
        let w = rect(100, 100, 400, 400);
        assert!(seen(&[MAIN], w, &[]));
        // The left half is covered, then a little more.
        assert!(seen(&[MAIN], w, &[rect(0, 0, 300, 800)]));
        assert!(!seen(&[MAIN], w, &[rect(0, 0, 301, 800)]));
        // Two that overlap count once.
        let twice = [rect(0, 0, 250, 800), rect(50, 0, 250, 800)];
        assert!(seen(&[MAIN], w, &twice));
        assert!(!seen(&[MAIN], w, &[MAIN]));
        // Two windows that together leave a corner.
        let corner = [rect(0, 0, 1000, 350), rect(0, 0, 350, 800)];
        assert!(!seen(&[MAIN], w, &corner));
    }

    #[test]
    fn what_is_off_the_screens_is_not_seen() {
        let w = rect(900, 0, 400, 400);
        assert!(!seen(&[MAIN], w, &[]));
        assert!(seen(&[MAIN, rect(1000, 0, 1000, 800)], w, &[]));
        assert!(!seen(&[], w, &[]));
        assert!(!seen(&[MAIN], rect(0, 0, 0, 10), &[]));
        let huge = rect(i64::MIN, i64::MIN, i64::MAX, i64::MAX);
        assert!(!seen(&[MAIN], huge, &[huge]));
    }

    #[test]
    fn only_browsers_are_looked_at() {
        let zen = "app.zen-browser.zen".to_owned();
        let s = Screens {
            displays: vec![MAIN],
            windows: vec![
                window(rect(0, 0, 900, 800), None),
                window(rect(0, 0, 1000, 800), Some("App.Zen-Browser.Zen")),
                window(rect(0, 0, 10, 10), Some("com.apple.mail")),
            ],
        };
        let found = s.browsers(&[zen]);
        assert_eq!(found.len(), 1);
        assert!(!found[0].seen);
        assert!(found[0].at.near(&rect(5, -5, 995, 810)));
        assert!(!found[0].at.near(&rect(0, 0, 900, 800)));
    }
}
