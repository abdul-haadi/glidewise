"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
let state = null;

function showError(msg) {
  const el = $("error");
  el.textContent = msg || "";
  el.hidden = !msg;
}

async function call(cmd, args) {
  try {
    showError("");
    return await invoke(cmd, args);
  } catch (e) {
    showError(String(e));
    throw e;
  }
}

function renderStatus(status, line) {
  const dot = $("brain-dot");
  dot.className = "dot " + ({ running: "ok", external: "ok", starting: "warn", failed: "bad" }[status.state] || "");
  $("brain-line").textContent = line;
  $("brain-detail").textContent = typeof status.detail === "string" ? status.detail : "";
}

function statusLine(status) {
  const spec = state ? providerSpec() : "";
  return {
    stopped: "Brain stopped",
    starting: "Starting the brain…",
    running: `Brain running (${spec})`,
    external: "Using a brain started outside the app",
    failed: "Brain not running",
  }[status.state] || status.state;
}

function providerSpec() {
  const p = state.providers.find((p) => p.name === state.settings.provider) || state.providers[0];
  const m = state.settings.model.trim() || p.default_model;
  return `${p.vendor}:${m}`;
}

function renderProvider() {
  const p = state.providers.find((p) => p.name === state.settings.provider) || state.providers[0];
  $("model").placeholder = p.default_model;
  $("provider-hint").textContent = p.key_hint + (p.key_account ? ` · key: ${p.key_account}` : "");
}

function renderKeys() {
  const box = $("keys");
  box.replaceChildren();
  for (const p of state.providers.filter((p) => p.key_account)) {
    const acct = p.key_account;
    const row = document.createElement("div");
    row.className = "key";
    const label = document.createElement("label");
    label.htmlFor = "key-" + acct;
    label.innerHTML = `<div></div><code class="muted"></code>`;
    label.firstChild.textContent = p.name;
    label.lastChild.textContent = acct;
    const input = document.createElement("input");
    input.type = "password";
    input.id = "key-" + acct;
    input.autocomplete = "off";
    input.spellcheck = false;
    input.placeholder = state.keys[acct] ? "Saved. Paste a new key to replace it." : "Paste key";
    const save = document.createElement("button");
    save.type = "button";
    save.className = "primary";
    save.textContent = "Save";
    save.addEventListener("click", async () => {
      if (!input.value.trim()) return;
      await call("set_key", { account: acct, value: input.value });
      input.value = "";
      await refresh();
    });
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Remove";
    remove.disabled = !state.keys[acct];
    remove.addEventListener("click", async () => {
      await call("delete_key", { account: acct });
      await refresh();
    });
    row.append(label, input, save, remove);
    box.append(row);
  }
}

function render() {
  const s = state.settings;
  $("version").textContent = `Version ${state.version} · Windows preview`;
  $("auto-start").checked = s.auto_start_brain;
  $("brain-url").value = s.brain_url;
  const sel = $("provider");
  if (!sel.options.length) {
    for (const p of state.providers) sel.add(new Option(p.name, p.name));
  }
  sel.value = s.provider;
  $("model").value = s.model;
  $("login").checked = state.open_at_login;
  $("drive-consent").checked = s.drive_consent;
  const cd = $("countdown");
  if (!cd.options.length) for (let i = 1; i <= 10; i++) cd.add(new Option(`${i} second${i > 1 ? "s" : ""}`, String(i)));
  cd.value = String(s.countdown);
  $("show-buddy").checked = s.show_buddy;
  renderProvider();
  renderKeys();
  renderStatus(state.status, state.status_line);
}

async function refresh() {
  state = await call("get_state");
  render();
  if (window.afterRefresh) window.afterRefresh();
}

async function saveSettings(patch) {
  state.settings = await call("save_settings", { settings: { ...state.settings, ...patch } });
  render();
}

$("auto-start").addEventListener("change", (e) => saveSettings({ auto_start_brain: e.target.checked }));
$("brain-url").addEventListener("change", (e) => saveSettings({ brain_url: e.target.value.trim() }));
$("provider").addEventListener("change", (e) => {
  const p = state.providers.find((p) => p.name === e.target.value);
  saveSettings({ provider: e.target.value, model: p ? p.default_model : "" });
});
$("model").addEventListener("change", (e) => saveSettings({ model: e.target.value.trim() }));
$("login").addEventListener("change", async (e) => {
  try {
    state.open_at_login = await call("set_open_at_login", { on: e.target.checked });
  } finally {
    $("login").checked = state.open_at_login;
  }
});
$("restart").addEventListener("click", () => call("restart_brain"));
$("setup").addEventListener("click", () => call("open_onboarding"));
$("drive-consent").addEventListener("change", (e) => saveSettings({ drive_consent: e.target.checked }));
$("countdown").addEventListener("change", (e) => saveSettings({ countdown: Number(e.target.value) }));
$("show-buddy").addEventListener("change", (e) => saveSettings({ show_buddy: e.target.checked }));
$("log").addEventListener("click", () => call("open_log"));

listen("brain-status", (e) => {
  if (state) state.status = e.payload;
  renderStatus(e.payload, statusLine(e.payload));
});

refresh();
