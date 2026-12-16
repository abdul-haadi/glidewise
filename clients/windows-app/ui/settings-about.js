"use strict";
// Settings > About and updates. Uses state, call, invoke, listen, $ from settings.js.
let update = null;

function renderUpdate() {
  if (!update) return;
  $("about-version").textContent = update.current;
  $("update-daily").checked = update.daily;
  const a = update.answer;
  const st = $("update-status");
  $("update-avail").hidden = !(a && a.status === "available");
  if (a) {
    if (a.status === "available") {
      st.textContent = `Glidewise ${a.version} is available.`;
      const mb = a.asset ? ` (${Math.round(a.asset.size / 1e6)} MB)` : "";
      $("update-text").textContent = `Version ${a.version}${mb}. Verified against the signed release before it runs. Glidewise restarts after installing.`;
    } else if (a.status === "error") {
      st.textContent = a.error || "The check failed.";
    } else {
      st.textContent = a.message || a.status;
    }
  }
  $("rollback-row").hidden = !update.rollback;
  if (update.rollback) $("rollback-text").textContent = `Go back to version ${update.rollback} (its installer is kept on this PC).`;
}

async function refreshUpdate() {
  update = await invoke("update_state");
  renderUpdate();
}

$("update-check").addEventListener("click", async () => {
  $("update-status").textContent = "Checking…";
  try {
    update = await invoke("update_check");
  } catch (e) {
    $("update-status").textContent = String(e);
    return;
  }
  renderUpdate();
});
$("update-install").addEventListener("click", async () => {
  $("update-install").disabled = true;
  $("update-text").textContent = "Downloading…";
  try {
    await invoke("update_install");
  } catch (e) {
    $("update-text").textContent = String(e);
    $("update-install").disabled = false;
  }
});
$("update-notes").addEventListener("click", () => {
  const a = update && update.answer;
  if (a && (a.notes_url || a.releases_url)) call("open_page", { url: a.notes_url || a.releases_url });
});
$("rollback").addEventListener("click", async () => {
  if (!confirm(`Install version ${update.rollback} again? Glidewise restarts.`)) return;
  try {
    await invoke("update_rollback");
  } catch (e) {
    $("rollback-text").textContent = String(e);
  }
});
$("update-daily").addEventListener("change", async (e) => {
  state.settings = await call("save_settings", { settings: { ...state.settings, update_daily: e.target.checked } });
  refreshUpdate();
});
listen("update-progress", ({ payload: p }) => {
  if (p.total) $("update-text").textContent = `Downloading… ${Math.round((100 * p.progress) / p.total)}%`;
});
listen("show-about", () => document.getElementById("about").scrollIntoView({ behavior: "smooth" }));
refreshUpdate();
