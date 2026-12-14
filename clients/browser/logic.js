// Pure helpers shared by the background page, the block page and tests.
// Mirrors core/src/ports.rs (DesiredState::level_for, bypassed).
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

  /** `youtube.com` covers `youtube.com` and `m.youtube.com`, not `notyoutube.com`. */
  function domainMatches(pattern, host) {
    const p = pattern.toLowerCase().replace(/\.$/, "");
    const h = host.toLowerCase().replace(/\.$/, "");
    if (!p) return false;
    return h === p || (h.length > p.length && h.endsWith("." + p));
  }

  /** Level for a host: the most specific domain entry, else the default. */
  function levelFor(state, host) {
    if (!state) return "allow";
    let best = null;
    for (const e of state.entries || []) {
      if (e.target.kind !== "domain" || !domainMatches(e.target.host, host)) continue;
      if (!best || e.target.host.length > best.target.host.length) best = e;
    }
    return best ? best.level : state.default || "allow";
  }

  function bypassed(state, host) {
    const b = state && state.bypass;
    if (!b) return false;
    if (!b.targets) return true;
    return b.targets.some((t) => t.kind === "domain" && domainMatches(t.host, host));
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

  /** What to do with a host now: {kind, seconds}. */
  function decide(state, host) {
    if (!host || bypassed(state, host)) return { kind: "allow", seconds: 0 };
    return describe(levelFor(state, host));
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

  return { hostOf, domainMatches, levelFor, bypassed, describe, decide, newer, dur };
})();

if (typeof module !== "undefined") module.exports = Clockblock;
