"use strict";

const $ = (id) => document.getElementById(id);

function item(list, text) {
  const li = document.createElement("li");
  li.textContent = text;
  $(list).appendChild(li);
}

async function render() {
  const { state, connected, status } = await browser.runtime.sendMessage({ type: "status" });
  $("conn").textContent = connected ? "Connected to clockblockd" : "clockblockd is not reachable (last rules still apply)";
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  const site = tab && Clockblock.siteOf(tab.url || "");
  if (site) {
    const section = Clockblock.sectionOf(state, site);
    $("site").textContent = `${section}: ${Clockblock.decide(state, site).kind}`;
  }
  if (!status) return;
  for (const b of status.budgets || []) {
    const dot = b.counting ? "● " : "";
    item("budgets", `${dot}${b.name}: ${b.videos ? `${b.videos.used} of ${b.videos.limit} videos` : `${Clockblock.dur(b.used_secs)} of ${Clockblock.dur(b.limit_secs)}`}`);
  }
  for (const a of status.active || []) item("active", `${a.name}: ${Clockblock.describe(a.level).kind}`);
  if (status.bypass) {
    $("bypass").textContent = `Bypass: ${Clockblock.dur(status.bypass.left_secs)} left`;
    $("end").hidden = false;
  }
}

$("end").addEventListener("click", async () => {
  await browser.runtime.sendMessage({ type: "endBypass" });
  window.close();
});

render();
