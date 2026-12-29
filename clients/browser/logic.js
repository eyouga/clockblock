// Pure helpers shared by the background page, the block page and tests.
// Mirrors core/src/ports.rs (DesiredState::level_for, bypassed) and
// model/src/category.rs (domain_matches with path sections, ADR 0035).
"use strict";

const Clockblock = (() => {
  /** "https://M.YouTube.com./x" → "m.youtube.com"; null for non-web URLs. */
  function hostOf(url) {
    try {
      const u = new URL(url);
      if (u.protocol !== "http:" && u.protocol !== "https:") return null;
      return u.hostname.toLowerCase().replace(/\.$/, "") || null;
    } catch (_) {
      return null;
    }
  }

  /**
   * The whole site of a URL, for enforcement inside the extension only:
   * "https://www.Instagram.com/direct/t/1/?x" → "www.instagram.com/direct/t/1".
   * Mirrors model/src/target.rs normalize_site.
   */
  function siteOf(url) {
    const host = hostOf(url);
    if (!host) return null;
    const path = new URL(url).pathname.toLowerCase().replace(/\/+$/, "");
    return path ? host + path : host;
  }

  function split(site) {
    const s = String(site).toLowerCase();
    const i = s.indexOf("/");
    return i < 0 ? [s.replace(/\.$/, ""), null] : [s.slice(0, i).replace(/\.$/, ""), s.slice(i).replace(/\/+$/, "") || null];
  }

  /**
   * `youtube.com` covers `youtube.com` and `m.youtube.com`, not `notyoutube.com`;
   * `instagram.com/direct` covers `www.instagram.com/direct/t/1`, not `/directory`.
   */
  function domainMatches(pattern, site) {
    const [ph, pp] = split(pattern);
    const [sh, sp] = split(site);
    if (!ph) return false;
    if (!(sh === ph || (sh.length > ph.length && sh.endsWith("." + ph)))) return false;
    if (!pp) return true;
    return !!sp && (sp === pp || sp.startsWith(pp + "/"));
  }

  /** Longer host first, then longer path (model/src/target.rs site_specificity). */
  function specificity(site) {
    const [h, p] = split(site);
    return [h.length, p ? p.length : 0];
  }

  function moreSpecific(a, b) {
    const [x, y] = [specificity(a), specificity(b)];
    return x[0] !== y[0] ? x[0] > y[0] : x[1] > y[1];
  }

  /** Level for a site: the most specific domain entry, else the default. */
  function levelFor(state, site) {
    if (!state) return "allow";
    let best = null;
    for (const e of state.entries || []) {
      if (e.target.kind !== "domain" || !domainMatches(e.target.host, site)) continue;
      if (!best || moreSpecific(e.target.host, best.target.host)) best = e;
    }
    return best ? best.level : state.default || "allow";
  }

  /**
   * What the extension tells the daemon about a page: the host plus the
   * longest section the rules name that covers it, never the page
   * ("www.instagram.com/direct" for a conversation, "www.instagram.com" for a
   * reel). ADR 0035.
   */
  function sectionOf(state, site) {
    if (!site) return null;
    const [host] = split(site);
    let best = null;
    for (const s of (state && state.sections) || []) {
      if (!domainMatches(s, site)) continue;
      const p = split(s)[1];
      if (p && (!best || p.length > best.length)) best = p;
    }
    return best ? host + best : host;
  }

  /**
   * What a report says about a tab: its section, which rules use, and for
   * the timeline (ADR 0043), when the daemon wants them, the title and the
   * address without user name, query and fragment; of the sites in `full`,
   * only without user name. Private windows give the section only. Null for
   * pages that aren't sites.
   */
  function shownBy(state, tab, titles, full = []) {
    const site = siteOf((tab && tab.url) || "");
    const section = sectionOf(state, site);
    if (!section) return null;
    const shown = { kind: "domain", host: section };
    if (titles && !tab.incognito) {
      const u = new URL(tab.url);
      shown.url = u.origin + u.pathname;
      if (full.some((f) => domainMatches(f, site))) shown.url += u.search + u.hash;
      if (tab.title) shown.title = tab.title;
    }
    return shown;
  }

  /**
   * Which video a page is, for budgets that count them (ADR 0047), or null.
   * Only where the address says it.
   */
  function videoOf(url) {
    const host = hostOf(url);
    if (!host) return null;
    const u = new URL(url);
    const on = (site) => domainMatches(site, host);
    const inPath = (re) => (u.pathname.match(re) || [])[1] || null;
    let id = null;
    if (on("youtube.com")) id = u.pathname === "/watch" ? u.searchParams.get("v") : inPath(/^\/(?:shorts|live)\/([^/]+)/);
    else if (on("instagram.com")) id = inPath(/\/reels?\/([^/]+)/);
    else if (on("tiktok.com")) id = inPath(/^\/@[^/]+\/video\/(\d+)/);
    else if (on("facebook.com")) id = u.pathname.startsWith("/watch") ? u.searchParams.get("v") : inPath(/^\/reel\/(\d+)/);
    return id ? `${host} ${id}` : null;
  }

  /**
   * Numbers for videos: the daemon only has to tell one from another, so it
   * isn't told which. `start` keeps two runs apart.
   */
  function numbering(start, most = 2000) {
    const known = new Map();
    let next = 0;
    return (video) => {
      if (!known.has(video)) {
        if (known.size >= most) known.delete(known.keys().next().value);
        known.set(video, next++);
      }
      return `${start}-${known.get(video)}`;
    };
  }

  /**
   * How long nobody touched the computer, in ms, from a browser that only
   * says whether it was within the last `seconds`.
   */
  function idleClock(seconds) {
    let since = null;
    return (idleState, now) => {
      if (idleState === "active") since = null;
      else if (since === null) since = now - seconds * 1000;
      return since === null ? 0 : Math.max(0, now - since);
    };
  }

  /**
   * What a report says about a tab that plays sound, for the daemon to work
   * out whether it can be seen (ADR 0055). Null if it can't be heard either.
   */
  function playingIn(tab, shown, win, focusedWindow) {
    if (!shown || !tab.audible || (tab.mutedInfo && tab.mutedInfo.muted)) return null;
    const playing = { ...shown, active: !!tab.active, focused: tab.windowId === focusedWindow };
    const places = win ? [win.left, win.top, win.width, win.height] : [];
    if (places.length && win.state !== "minimized" && places.every(Number.isFinite)) {
      const [x, y, w, h] = places.map(Math.round);
      playing.window = { x, y, w, h };
    }
    return playing;
  }

  function bypassed(state, site) {
    const b = state && state.bypass;
    if (!b) return false;
    if (!b.targets) return true;
    return b.targets.some((t) => t.kind === "domain" && domainMatches(t.host, site));
  }

  /** "allow" | "warn" | "block" | {friction: {kind, ms}} → a simple shape. */
  function describe(level) {
    if (typeof level === "string") return { kind: level, seconds: 0 };
    if (level && level.friction) {
      const f = level.friction;
      return { kind: "friction", seconds: f.kind === "delay" ? Math.round((f.ms || 0) / 1000) : 5 };
    }
    return { kind: "allow", seconds: 0 };
  }

  /** What to do with a site now: {kind, seconds}. */
  function decide(state, site) {
    if (!site || bypassed(state, site)) return { kind: "allow", seconds: 0 };
    return describe(levelFor(state, site));
  }

  /** "4 of 5 videos", "20m of 30m", from a reason's or status' text. */
  function usedOf(used, limit) {
    return `${String(used).replace(/ videos?$/, "")} of ${limit}`;
  }

  function newer(a, b) {
    if (!b) return true;
    return a.epoch !== b.epoch || a.version > b.version;
  }

  function dur(secs) {
    const h = Math.floor(secs / 3600);
    const m = Math.floor((secs % 3600) / 60);
    if (!h && !m) return `${secs}s`;
    if (!h) return `${m}m`;
    return m ? `${h}h${String(m).padStart(2, "0")}m` : `${h}h`;
  }

  return { hostOf, siteOf, sectionOf, shownBy, videoOf, numbering, idleClock, playingIn, usedOf, domainMatches, levelFor, bypassed, describe, decide, newer, dur };
})();

if (typeof module !== "undefined") module.exports = Clockblock;
