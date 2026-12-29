// node --test clients/browser/logic.test.js
"use strict";

const test = require("node:test");
const assert = require("node:assert");
const C = require("./logic.js");

const state = {
  epoch: 1,
  version: 3,
  default: "allow",
  entries: [
    { target: { kind: "domain", host: "youtube.com" }, level: "block" },
    { target: { kind: "domain", host: "music.youtube.com" }, level: "allow" },
    { target: { kind: "domain", host: "bsky.app" }, level: { friction: { kind: "delay", ms: 60000 } } },
    { target: { kind: "app", platform_id: "com.valvesoftware.steam" }, level: "block" },
  ],
  bypass: null,
};

test("hosts come from web URLs only", () => {
  assert.strictEqual(C.hostOf("https://M.YouTube.com./watch?v=1"), "m.youtube.com");
  assert.strictEqual(C.hostOf("about:blank"), null);
  assert.strictEqual(C.hostOf("moz-extension://x/blocked.html"), null);
  assert.strictEqual(C.hostOf("not a url"), null);
});

test("most specific domain entry wins", () => {
  assert.strictEqual(C.levelFor(state, "www.youtube.com"), "block");
  assert.strictEqual(C.levelFor(state, "a.music.youtube.com"), "allow");
  assert.strictEqual(C.levelFor(state, "notyoutube.com"), "allow");
  assert.deepStrictEqual(C.decide(state, "bsky.app"), { kind: "friction", seconds: 60 });
  assert.strictEqual(C.levelFor({ ...state, default: "block" }, "docs.rs"), "block");
});

test("bypass allows covered hosts", () => {
  const all = { ...state, bypass: { until: { wall: 0 }, targets: null } };
  assert.strictEqual(C.decide(all, "youtube.com").kind, "allow");
  const one = { ...state, bypass: { until: { wall: 0 }, targets: [{ kind: "domain", host: "youtube.com" }] } };
  assert.strictEqual(C.decide(one, "m.youtube.com").kind, "allow");
  assert.strictEqual(C.decide(one, "bsky.app").kind, "friction");
});

test("sites keep their path for enforcement only", () => {
  assert.strictEqual(C.siteOf("https://www.Instagram.com/direct/t/1/?x=1#y"), "www.instagram.com/direct/t/1");
  assert.strictEqual(C.siteOf("https://bsky.app/"), "bsky.app");
  assert.strictEqual(C.siteOf("about:blank"), null);
  assert.ok(C.domainMatches("instagram.com/direct", "www.instagram.com/direct/t/1"));
  assert.ok(!C.domainMatches("instagram.com/direct", "instagram.com/directory"));
  assert.ok(!C.domainMatches("instagram.com/direct", "instagram.com"));
  assert.ok(C.domainMatches("instagram.com", "instagram.com/reels/x"));
});

test("sections: most specific entry, reported without the page", () => {
  const s = {
    ...state,
    entries: [
      { target: { kind: "domain", host: "instagram.com" }, level: "block" },
      { target: { kind: "domain", host: "instagram.com/direct" }, level: "allow" },
      { target: { kind: "domain", host: "www.instagram.com/direct/requests" }, level: "warn" },
    ],
    sections: ["instagram.com/direct", "instagram.com/direct/requests"],
  };
  assert.strictEqual(C.levelFor(s, "www.instagram.com/reels/1"), "block");
  assert.strictEqual(C.levelFor(s, "www.instagram.com/direct/t/1"), "allow");
  assert.strictEqual(C.levelFor(s, "www.instagram.com/direct/requests/2"), "warn");
  // The longer host wins over a path on a shorter one (as in the core).
  const t = { ...s, entries: [...s.entries, { target: { kind: "domain", host: "www.instagram.com" }, level: "warn" }] };
  assert.strictEqual(C.levelFor(t, "www.instagram.com/direct/t/1"), "warn");
  assert.strictEqual(C.sectionOf(s, "www.instagram.com/direct/t/123"), "www.instagram.com/direct");
  assert.strictEqual(C.sectionOf(s, "www.instagram.com/direct/requests/9"), "www.instagram.com/direct/requests");
  assert.strictEqual(C.sectionOf(s, "www.instagram.com/reels/abc"), "www.instagram.com");
  assert.strictEqual(C.sectionOf(state, "bsky.app/profile/x"), "bsky.app");
});

test("versions and durations", () => {
  assert.ok(C.newer({ epoch: 1, version: 4 }, state));
  assert.ok(!C.newer({ epoch: 1, version: 3 }, state));
  assert.ok(C.newer({ epoch: 2, version: 1 }, state));
  assert.strictEqual(C.dur(3900), "1h05m");
  assert.strictEqual(C.dur(45), "45s");
});

test("a tab's title and address go along when wanted, never from private windows", () => {
  const s = { ...state, sections: ["instagram.com/direct"] };
  const tab = {
    url: "https://me:pass@www.Instagram.com/direct/t/1?token=x#y",
    title: "Chat",
    incognito: false,
  };
  const section = { kind: "domain", host: "www.instagram.com/direct" };
  assert.deepStrictEqual(C.shownBy(s, tab, false), section);
  assert.deepStrictEqual(C.shownBy(s, tab, true), {
    ...section,
    title: "Chat",
    url: "https://www.instagram.com/direct/t/1",
  });
  assert.deepStrictEqual(C.shownBy(s, { ...tab, incognito: true }, true), section);
  // The whole address on chosen sites, still not from private windows.
  const whole = "https://www.instagram.com/direct/t/1?token=x#y";
  assert.strictEqual(C.shownBy(s, tab, true, ["instagram.com"]).url, whole);
  assert.strictEqual(C.shownBy(s, tab, true, ["youtube.com"]).url, "https://www.instagram.com/direct/t/1");
  assert.deepStrictEqual(C.shownBy(s, tab, false, ["instagram.com"]), section);
  assert.deepStrictEqual(C.shownBy(s, { ...tab, incognito: true }, true, ["instagram.com"]), section);
  assert.strictEqual(C.shownBy(s, { url: "about:config", title: "x" }, true), null);
  assert.strictEqual(C.shownBy(s, undefined, true), null);
});

test("which video a page is", () => {
  const v = (url) => C.videoOf(url);
  assert.strictEqual(v("https://www.youtube.com/watch?v=aqz-KE&t=5"), "www.youtube.com aqz-KE");
  assert.strictEqual(v("https://www.youtube.com/watch?t=9&v=aqz-KE"), v("https://www.youtube.com/watch?v=aqz-KE"));
  assert.strictEqual(v("https://m.youtube.com/shorts/Ab_1?feature=share"), "m.youtube.com Ab_1");
  assert.strictEqual(v("https://www.instagram.com/reels/C1x/"), "www.instagram.com C1x");
  assert.strictEqual(v("https://www.instagram.com/someone/reel/C1x/"), "www.instagram.com C1x");
  assert.strictEqual(v("https://www.tiktok.com/@a.b/video/123?x"), "www.tiktok.com 123");
  assert.strictEqual(v("https://www.facebook.com/reel/42"), "www.facebook.com 42");
  for (const no of ["https://www.youtube.com/", "https://www.youtube.com/shorts", "https://www.instagram.com/direct/t/1",
    "https://notyoutube.com/shorts/1", "https://www.tiktok.com/foryou", "about:blank"]) {
    assert.strictEqual(v(no), null, no);
  }
  const n = C.numbering("s", 2);
  assert.deepStrictEqual([n("a"), n("b"), n("a"), n("c"), n("a")], ["s-0", "s-1", "s-0", "s-2", "s-3"]);
  assert.strictEqual(C.usedOf("4 videos", "5 videos"), "4 of 5 videos");
  assert.strictEqual(C.usedOf("20m", "30m"), "20m of 30m");
});

test("how long nobody touched it", () => {
  const idle = C.idleClock(15);
  assert.strictEqual(idle("active", 100_000), 0);
  // Noticed after 15 seconds, or a little later.
  assert.strictEqual(idle("idle", 118_000), 15_000);
  assert.strictEqual(idle("idle", 200_000), 97_000);
  assert.strictEqual(idle("locked", 201_000), 98_000);
  assert.strictEqual(idle("active", 202_000), 0);
  assert.strictEqual(idle("idle", 300_000), 15_000);
  // The clock was put back.
  assert.strictEqual(idle("idle", 1_000), 0);
});

test("what plays sound, and where", () => {
  const shown = { kind: "domain", host: "youtube.com" };
  const tab = { audible: true, active: true, windowId: 7, mutedInfo: { muted: false } };
  const win = { left: 10.4, top: -20, width: 800, height: 600, state: "normal" };
  const window = { x: 10, y: -20, w: 800, h: 600 };
  assert.deepStrictEqual(C.playingIn(tab, shown, win, 7), { ...shown, active: true, focused: true, window });
  assert.deepStrictEqual(C.playingIn({ ...tab, active: false }, shown, win, null), {
    ...shown, active: false, focused: false, window,
  });
  // Nowhere to be seen.
  const nowhere = { ...shown, active: true, focused: false };
  assert.deepStrictEqual(C.playingIn(tab, shown, { ...win, state: "minimized" }, 1), nowhere);
  assert.deepStrictEqual(C.playingIn(tab, shown, null, 1), nowhere);
  // Nor to be heard, or no site.
  assert.strictEqual(C.playingIn({ ...tab, mutedInfo: { muted: true } }, shown, win, 7), null);
  assert.strictEqual(C.playingIn({ ...tab, audible: false }, shown, win, 7), null);
  assert.strictEqual(C.playingIn(tab, null, win, 7), null);
});
