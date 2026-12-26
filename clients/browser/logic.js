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

  return { hostOf, siteOf, sectionOf, shownBy, domainMatches, levelFor, bypassed, describe, decide, newer, dur };
})();

if (typeof module !== "undefined") module.exports = Clockblock;
