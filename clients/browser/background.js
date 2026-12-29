// clockblock browser extension (ADR 0030): activity source (active tab's
// site) and site enforcer. Talks to clockblockd through the native
// messaging host `org.clockblock.nmh`. Decides nothing: levels come from
// the daemon's desired state. The last state is kept, so rules still apply
// while the daemon restarts.
//
// Sites can have sections (instagram.com/direct, ADR 0035). The full URL is
// only used here, to pick the level; the daemon only ever hears the host plus
// the section the rules name (Clockblock.sectionOf), never the page.
"use strict";

const NMH = "org.clockblock.nmh";
const BLOCK_PAGE = browser.runtime.getURL("blocked.html");
/** The least a browser can tell. */
const IDLE_SECONDS = 15;
/** Away, for a daemon that can't tell from the time without input itself. */
const AFK_MS = 180_000;

let port = null;
let connected = false;
let nextId = 1;
const callbacks = new Map();
let state = null;
let sourceName = "browser";
let focusedWindow = null;
let lastStatus = null;
// Sections whose warning was shown, for this state version.
let warned = new Set();

// ---- daemon connection ----------------------------------------------------

function call(method, params = {}) {
  return new Promise((resolve, reject) => {
    if (!port || !connected) return reject(new Error("clockblockd is not reachable"));
    const id = nextId++;
    callbacks.set(id, { resolve, reject });
    port.postMessage({ jsonrpc: "2.0", id, method, params });
    setTimeout(() => {
      if (callbacks.delete(id)) reject(new Error("no answer from clockblockd"));
    }, 15000);
  });
}

function connect() {
  try {
    port = browser.runtime.connectNative(NMH);
  } catch (e) {
    port = null;
    setTimeout(connect, 5000);
    return;
  }
  connected = true;
  port.onMessage.addListener(onMessage);
  port.onDisconnect.addListener(() => {
    connected = false;
    port = null;
    for (const cb of callbacks.values()) cb.reject(new Error("disconnected"));
    callbacks.clear();
    updateBadge();
    setTimeout(connect, 3000);
  });
  call("ipc.hello", { min: "1.0", max: "1.0", client: `extension-${sourceName}` })
    .then(() => call("state.subscribe"))
    .then((s) => {
      applyState(s);
      report();
      refreshStatus();
    })
    .catch(() => {});
}

function onMessage(msg) {
  if (msg.id !== undefined && callbacks.has(msg.id)) {
    const cb = callbacks.get(msg.id);
    callbacks.delete(msg.id);
    if (msg.error) cb.reject(new Error(msg.error.message));
    else cb.resolve(msg.result);
    return;
  }
  if (msg.method === "state.changed") applyState(msg.params);
  else if (msg.method === "notice") showNotice(msg.params);
  else if (msg.method === "host.error") connected = false;
}

// ---- desired state ----------------------------------------------------------

function applyState(s) {
  if (!s || !Clockblock.newer(s, state)) return;
  state = s;
  warned = new Set();
  browser.storage.local.set({ state });
  enforceAllTabs();
  updateBadge();
  browser.runtime.sendMessage({ type: "state", state }).catch(() => {});
}

async function enforceAllTabs() {
  const tabs = await browser.tabs.query({});
  for (const tab of tabs) enforceTab(tab.id, tab.url);
}

/** `host` on the block page is the section: what it explains and bypasses. */
function blockUrl(url, section, d) {
  const q = new URLSearchParams({ url, host: section, mode: d.kind, secs: String(d.seconds) });
  return `${BLOCK_PAGE}?${q}`;
}

/** The block page to show for a URL now, or null (warnings are shown here). */
function verdict(url) {
  const site = Clockblock.siteOf(url || "");
  if (!site) return null;
  const section = Clockblock.sectionOf(state, site);
  const d = Clockblock.decide(state, site);
  if (d.kind === "block" || d.kind === "friction") {
    return blockUrl(url, section, d);
  }
  if (d.kind === "warn") warn(section);
  return null;
}

function enforceTab(tabId, url) {
  const to = verdict(url);
  if (to) browser.tabs.update(tabId, { url: to }).catch(() => {});
}

function warn(host) {
  if (warned.has(host)) return;
  warned.add(host);
  browser.notifications.create(`warn-${host}`, {
    type: "basic",
    iconUrl: "icon.svg",
    title: `clockblock: ${host}`,
    message: "Close to its limit, or outside its time. Use it with intent.",
  });
}

// Catch navigations before the page loads. In-page navigations (sites that
// change the address without loading, like Instagram going to /direct) come
// through tabs.onUpdated below.
browser.webRequest.onBeforeRequest.addListener(
  (details) => {
    if (details.tabId < 0) return {};
    const to = verdict(details.url);
    return to ? { redirectUrl: to } : {};
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame"] },
  ["blocking"]
);

// ---- activity source ----------------------------------------------------------

/** Whether the daemon keeps titles and addresses (ADR 0043): it says so. */
let wantsTitles = false;
/** Sites whose address it keeps whole. */
let fullAddresses = [];

const numberOf = Clockblock.numbering(Date.now().toString(36));

function shownBy(tab) {
  const shown = Clockblock.shownBy(state, tab, wantsTitles, fullAddresses);
  const video = shown && Clockblock.videoOf(tab.url);
  if (video) shown.video = numberOf(video);
  return shown;
}

const idleFor = Clockblock.idleClock(IDLE_SECONDS);

/**
 * The tab in front, also while nobody touches it: how long that has been
 * comes along, and the daemon decides what it means. Beside it, what plays
 * sound, for the daemon to work out whether it can be seen (ADR 0055).
 */
async function activity() {
  const idleState = await browser.idle.queryState(IDLE_SECONDS);
  const idle = idleFor(idleState, Date.now());
  const locked = idleState === "locked";
  const seen = { state: locked || idle >= AFK_MS ? "afk" : "active", idle_ms: idle, targets: [], playing: [] };
  if (locked) seen.away = "locked";
  if (focusedWindow !== null) {
    const [tab] = await browser.tabs.query({ active: true, windowId: focusedWindow });
    const shown = shownBy(tab);
    if (shown) seen.targets.push(shown);
  }
  for (const tab of await browser.tabs.query({ audible: true })) {
    const win = await browser.windows.get(tab.windowId).catch(() => null);
    const playing = Clockblock.playingIn(tab, shownBy(tab), win, focusedWindow);
    if (playing) seen.playing.push(playing);
  }
  return seen;
}

async function report() {
  if (!connected) return;
  try {
    const r = await call("activity.report", { source: sourceName, kind: "browser", ...(await activity()) });
    const wanted = !!r && r.titles === true;
    const begins = wanted && !wantsTitles;
    wantsTitles = wanted;
    fullAddresses = (r && r.full_addresses) || [];
    if (begins) report();
  } catch (_) {
    // The next report says it again.
  }
}

browser.tabs.onActivated.addListener(() => report());
browser.tabs.onUpdated.addListener((tabId, change, tab) => {
  if (change.url) {
    enforceTab(tabId, change.url);
    if (tab.active) report();
  }
  if (change.audible !== undefined || change.mutedInfo || (change.title && tab.active)) report();
});
browser.windows.onFocusChanged.addListener((windowId) => {
  focusedWindow = windowId === browser.windows.WINDOW_ID_NONE ? null : windowId;
  report();
});
browser.idle.setDetectionInterval(IDLE_SECONDS);
browser.idle.onStateChanged.addListener(() => report());
setInterval(report, 5000);

// ---- status, notices, messages from pages ------------------------------------------

async function refreshStatus() {
  try {
    lastStatus = await call("status");
  } catch (_) {
    lastStatus = null;
  }
  updateBadge();
  return lastStatus;
}
setInterval(refreshStatus, 30000);

function updateBadge() {
  const text = !connected ? "off" : state && Clockblock.describe(state.default).kind !== "allow" ? "◉" : "";
  browser.browserAction.setBadgeText({ text });
  browser.browserAction.setBadgeBackgroundColor({ color: connected ? "#555" : "#b33" });
}

function showNotice(n) {
  let title = "clockblock";
  let message = "";
  if (n.kind === "budget") {
    title = n.name;
    const lvl = Clockblock.describe(n.level).kind;
    const again = n.window === "visit" ? "Closed for a few minutes." : `Resets in ${Clockblock.dur(n.resets_in_secs)}.`;
    if (n.videos && lvl === "warn") message = "Close to the last video.";
    else if (n.videos && lvl === "block") message = `That was the last video. ${again}`;
    else if (lvl === "warn") message = n.left_secs != null ? `${Clockblock.dur(n.left_secs)} left` : "Getting close.";
    else if (lvl === "friction") message = "Limit reached: a short pause, then one more minute.";
    else if (lvl === "block") message = `Time is up. Resets in ${Clockblock.dur(n.resets_in_secs)}.`;
  } else if (n.kind === "change_applied") {
    message = `Rule change applied: ${n.summary}`;
  } else if (n.kind === "bypass_ended") {
    message = "Bypass ended: your rules apply again.";
  }
  if (message) {
    browser.notifications.create({ type: "basic", iconUrl: "icon.svg", title, message });
  }
  refreshStatus();
}

/** Closes a tab. Going back could lead to the same pause. */
async function leave(tab) {
  const all = await browser.tabs.query({ windowId: tab.windowId });
  // The last one would take the window along.
  if (all.length === 1) await browser.tabs.create({ windowId: tab.windowId });
  await browser.tabs.remove(tab.id);
}

browser.runtime.onMessage.addListener((msg, sender) => {
  switch (msg.type) {
    case "get":
      return Promise.resolve({ state, connected, status: lastStatus });
    case "status":
      return refreshStatus().then((status) => ({ state, connected, status }));
    case "explain":
      return call("explain", { target: { kind: "domain", host: msg.host } });
    case "passPause":
      return call("pause.pass", { target: { kind: "domain", host: msg.host }, answer: msg.answer }).then((r) => {
        // Before the page goes back: it would be paused again.
        applyState(r.state);
        return true;
      });
    case "leavePause":
      return call("pause.leave", { target: { kind: "domain", host: msg.host } })
        .catch(() => {})
        .then(() => leave(sender.tab));
    case "bypass":
      return call("bypass.start", {
        reason: msg.reason,
        duration: msg.duration,
        targets: msg.host ? [{ kind: "domain", host: msg.host }] : null,
      });
    case "endBypass":
      return call("bypass.end");
    default:
      return undefined;
  }
});

// ---- start ----------------------------------------------------------------------

(async () => {
  try {
    const info = await browser.runtime.getBrowserInfo();
    sourceName = (info.name || "browser").toLowerCase().replace(/[^a-z0-9]+/g, "-");
  } catch (_) {}
  const saved = await browser.storage.local.get("state");
  if (saved.state) {
    state = saved.state;
    enforceAllTabs();
  }
  const win = await browser.windows.getLastFocused().catch(() => null);
  focusedWindow = win && win.focused ? win.id : null;
  updateBadge();
  connect();
})();
