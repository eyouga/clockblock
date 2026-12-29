"use strict";

const params = new URLSearchParams(location.search);
const url = params.get("url") || "";
const host = params.get("host") || "";
const mode = params.get("mode") || "block";
let secs = Number(params.get("secs") || "0");

const $ = (id) => document.getElementById(id);
$("host").textContent = host;
document.title = `${host} · clockblock`;

function goBack() {
  if (url) location.replace(url);
}

if (mode === "friction") {
  $("title").textContent = "Pause";
  $("friction").hidden = false;
  const btn = $("continue");
  const tick = () => {
    if (secs <= 0) {
      btn.disabled = false;
      btn.textContent = "Continue";
      return;
    }
    btn.textContent = `Continue (${secs})`;
    secs -= 1;
    setTimeout(tick, 1000);
  };
  tick();
  btn.addEventListener("click", async () => {
    await browser.runtime.sendMessage({ type: "passFriction", host });
    goBack();
  });
}

function reasonText(r) {
  const d = r.detail || {};
  if (d.kind === "budget") {
    if (d.window === "visit") return `${r.name}: ${d.limit} each time you open it. Open again in a few minutes.`;
    return `${r.name}: ${Clockblock.usedOf(d.used, d.limit)} used. Resets in ${Clockblock.dur(d.resets_in_secs)}.`;
  }
  if (d.kind === "focus") return `${r.name}: only the sites and apps you chose work now.`;
  if (d.kind === "schedule") return `${r.name}.`;
  return r.name;
}

browser.runtime
  .sendMessage({ type: "explain", host })
  .then((e) => {
    const list = $("reasons");
    if (e.test) {
      const li = document.createElement("li");
      li.textContent = `Test block: ends in ${Clockblock.dur(e.test.left_secs >= 60 ? Math.ceil(e.test.left_secs / 60) * 60 : e.test.left_secs)}. End it from the control center or with clockblockctl test --end.`;
      list.appendChild(li);
    }
    for (const r of e.because || []) {
      const li = document.createElement("li");
      li.textContent = reasonText(r);
      list.appendChild(li);
    }
  })
  .catch(() => {
    const li = document.createElement("li");
    li.textContent = "Blocked by your clockblock rules (the daemon is not reachable right now).";
    $("reasons").appendChild(li);
  });

$("bypass-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  $("error").textContent = "";
  try {
    await browser.runtime.sendMessage({
      type: "bypass",
      reason: $("reason").value,
      duration: $("duration").value,
      host: $("everything").checked ? null : host,
    });
    goBack();
  } catch (e) {
    $("error").textContent = e.message || String(e);
  }
});

// Go back on our own when the rules allow the page again (bypass, reset).
browser.runtime.onMessage.addListener((msg) => {
  const site = Clockblock.siteOf(url) || host;
  if (msg.type === "state" && Clockblock.decide(msg.state, site).kind === "allow") goBack();
});
