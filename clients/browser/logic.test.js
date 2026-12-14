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

test("versions and durations", () => {
  assert.ok(C.newer({ epoch: 1, version: 4 }, state));
  assert.ok(!C.newer({ epoch: 1, version: 3 }, state));
  assert.ok(C.newer({ epoch: 2, version: 1 }, state));
  assert.strictEqual(C.dur(3900), "1h05m");
  assert.strictEqual(C.dur(45), "45s");
});
