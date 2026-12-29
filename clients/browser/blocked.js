"use strict";

const params = new URLSearchParams(location.search);
const url = params.get("url") || "";
const host = params.get("host") || "";
const mode = params.get("mode") || "block";
const secs = Number(params.get("secs") || "0");

const $ = (id) => document.getElementById(id);
$("host").textContent = host;
document.title = `${host} · clockblock`;

function goBack() {
  if (url) location.replace(url);
}

// What a pause asks for comes from the daemon, which also says whether it
// was done right (ADR 0048).
function countDown(secs) {
  const btn = $("continue");
  const tick = () => {
    btn.disabled = secs > 0;
    btn.textContent = secs > 0 ? `Continue (${secs})` : "Continue";
    if (secs-- > 0) setTimeout(tick, 1000);
  };
  tick();
}

function showTask(task) {
  if (task.kind === "phrase") {
    $("task").textContent = `To go on, type: “${task.text}”`;
    const typed = $("typed");
    typed.hidden = false;
    typed.addEventListener("paste", (e) => e.preventDefault());
    typed.addEventListener("drop", (e) => e.preventDefault());
    typed.addEventListener("input", () => {
      $("continue").disabled = !typed.value.trim();
      $("not-yet").textContent = "";
    });
    typed.addEventListener("keydown", (e) => {
      if (e.key === "Enter") $("continue").click();
    });
    typed.focus();
    return;
  }
  if (task.kind === "scan") {
    const what = task.label ? ` (${task.label})` : "";
    $("task").textContent = `This pause asks for a code${what}. It can only be scanned with the phone: here you wait instead.`;
  }
  countDown(task.secs || 0);
}

if (mode === "friction") {
  $("title").textContent = "Pause";
  $("friction").hidden = false;
  $("leave").addEventListener("click", () => browser.runtime.sendMessage({ type: "leavePause", host }));
  $("continue").addEventListener("click", async () => {
    try {
      await browser.runtime.sendMessage({ type: "passPause", host, answer: $("typed").value || null });
      goBack();
    } catch (e) {
      $("not-yet").textContent = e.message || String(e);
    }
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
    if (mode === "friction") showTask(e.pause || { kind: "wait", secs });
    if (e.turned_back) {
      $("turned-back").textContent = `You turned back ${e.turned_back === 1 ? "once" : `${e.turned_back} times`} today.`;
    }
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
    if (mode === "friction") showTask({ kind: "wait", secs });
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
