"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const LANG_NAMES = { en: "English", es: "Spanish", fr: "French", de: "German", pt: "Portuguese (Brazil)", ar: "Arabic", hi: "Hindi", zh: "Chinese", ja: "Japanese", ko: "Korean", ru: "Russian" };
let v = null;
let practiceTask = null;

function showError(msg) {
  $("error").textContent = msg || "";
  $("error").hidden = !msg;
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

async function saveSettings(patch) {
  v.settings = await call("save_settings", { settings: { ...v.settings, ...patch } });
  await refresh();
}

function provider() {
  return v.providers.find((p) => p.name === v.settings.provider) || v.providers[0];
}

function renderAgent() {
  const box = $("providers");
  box.replaceChildren(
    ...v.providers.map((p) => {
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", String(p.name === v.settings.provider));
      const name = document.createElement("strong");
      name.textContent = p.name;
      const hint = document.createElement("span");
      hint.className = "muted";
      hint.textContent = p.key_account ? (v.keys[p.key_account] ? "Key saved" : "Needs a key") : p.vendor === "fake" ? "No key, no network" : "Runs on this PC";
      b.append(name, hint);
      b.addEventListener("click", () => saveSettings({ provider: p.name, model: p.default_model }));
      return b;
    }),
  );
  const p = provider();
  $("key-box").hidden = !p.key_account;
  if (p.key_account) {
    $("key-label").textContent = `${p.name} API key`;
    $("key").placeholder = v.keys[p.key_account] ? "Saved. Paste a new key to replace it." : "Paste key";
    $("key-hint").textContent = `Get one at ${p.key_hint}. Kept as ${p.key_account} in Windows Credential Manager.`;
  }
  $("model").value = v.settings.model;
  $("model").placeholder = p.default_model;
}

async function renderChecks() {
  const box = $("checks");
  box.innerHTML = '<p class="muted">Checking…</p>';
  let checks = [];
  try {
    checks = await invoke("permission_checks");
  } catch (e) {
    box.textContent = String(e);
    return;
  }
  box.replaceChildren(
    ...checks.map((c) => {
      const row = document.createElement("div");
      row.className = "check";
      const mark = document.createElement("span");
      mark.className = "mark " + (c.id === "admin" ? "" : c.ok ? "ok" : "bad");
      mark.textContent = c.id === "admin" ? "ⓘ" : c.ok ? "✓" : "✕";
      mark.setAttribute("aria-label", c.ok ? "OK" : "Needs attention");
      const text = document.createElement("div");
      const t = document.createElement("strong");
      t.textContent = c.name;
      const d = document.createElement("p");
      d.className = "muted small";
      d.textContent = c.detail;
      text.append(t, d);
      row.append(mark, text);
      if (c.fix && !c.ok) {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = "Open Settings";
        b.addEventListener("click", () => call("open_privacy", { uri: c.fix }));
        row.append(b);
      } else {
        row.append(document.createElement("span"));
      }
      return row;
    }),
  );
}

function renderVoice() {
  $("voice-local").checked = v.settings.voice_local;
  const sel = $("language");
  if (!sel.options.length) {
    sel.add(new Option("Detect automatically", ""));
    for (const c of v.languages) sel.add(new Option(LANG_NAMES[c] || c, c));
  }
  sel.value = v.settings.voice_language;
  // The real shortcuts: the talk default depends on this PC's keyboards.
  invoke("voice_state").then(
    (vs) => {
      $("talk-keys").textContent = vs.talk_display;
      $("open-keys").textContent = vs.open_display;
    },
    () => {},
  );
}

function render() {
  for (const s of document.querySelectorAll("section[data-step]")) s.hidden = s.dataset.step !== v.step;
  const tab = { agent: 1, share: 1, permissions: 2, voice: 3 }[v.step];
  for (const li of document.querySelectorAll(".tabs li")) {
    const n = Number(li.dataset.tab);
    li.classList.toggle("on", n === tab);
    li.classList.toggle("done", tab ? n < tab : true);
  }
  $("position").textContent = v.position;
  $("back").hidden = !v.can_back;
  $("skip").hidden = !v.can_skip;
  $("next").textContent = v.step === "practice" ? "Done" : "Continue";
  $("next").disabled = !v.can_continue;
  $("next").hidden = v.step === "share" && v.needs_consent;
  $("foot-note").textContent =
    v.step === "share" && v.needs_consent ? "" : v.step === "practice" ? "Finishes setup. You can change all of this in Settings." : "";
  if (v.step === "agent") renderAgent();
  if (v.step === "share") {
    $("disclosure").textContent = v.disclosure;
    $("accept").hidden = !v.needs_consent;
    $("new-companies").textContent =
      v.needs_consent && v.unaccepted.length ? `New since you last agreed: ${v.unaccepted.join(", ")}.` : "";
  }
  if (v.step === "voice") renderVoice();
}

async function refresh() {
  v = await call("onboarding_state");
  render();
}

async function move(action) {
  try {
    showError("");
    const before = v.step;
    v = await invoke("onboarding_move", { action });
    render();
    if (v.step === "permissions" && before !== "permissions") renderChecks();
  } catch (e) {
    showError(String(e));
  }
}

$("next").addEventListener("click", () => move("next"));
$("back").addEventListener("click", () => move("back"));
$("skip").addEventListener("click", () => move("skip"));
$("model").addEventListener("change", (e) => saveSettings({ model: e.target.value.trim() }));
$("accept").addEventListener("click", async () => {
  await call("accept_consent");
  await refresh();
  move("next");
});
$("recheck").addEventListener("click", async () => {
  await renderChecks();
  await refresh();
});
$("voice-local").addEventListener("change", (e) => saveSettings({ voice_local: e.target.checked }));
$("language").addEventListener("change", (e) => saveSettings({ voice_language: e.target.value }));

async function saveKey(force) {
  const p = provider();
  const res = $("key-result");
  res.className = "small";
  res.textContent = "Checking with " + p.name + "…";
  $("key-force").hidden = true;
  try {
    const r = await invoke("check_key", { provider: p.name, key: $("key").value, force });
    res.textContent = r.message;
    res.className = "small " + (r.saved ? "key-good" : "key-bad");
    if (r.saved) $("key").value = "";
    $("key-force").hidden = r.saved || r.verdict !== "unreachable";
    await refresh();
  } catch (e) {
    res.textContent = String(e);
    res.className = "small key-bad";
  }
}
$("key-save").addEventListener("click", () => saveKey(false));
$("key-force").addEventListener("click", () => saveKey(true));
$("key").addEventListener("keydown", (e) => {
  if (e.key === "Enter") saveKey(false);
});

async function practice(instant) {
  $("practice-out").hidden = false;
  $("practice-steps").replaceChildren();
  $("practice-said").textContent = "";
  $("practice-state").textContent = "Starting…";
  practiceTask = "pending";
  try {
    await call("practice_run", { instant });
  } catch {
    practiceTask = null;
    $("practice-state").textContent = "";
  }
}
$("try-instant").addEventListener("click", () => practice(true));
$("try-screen").addEventListener("click", () => practice(false));

listen("session", ({ payload: e }) => {
  if (!practiceTask || !v || v.step !== "practice") return;
  const add = (text, bad) => {
    const li = document.createElement("li");
    li.textContent = text;
    if (bad) li.className = "bad";
    $("practice-steps").append(li);
  };
  switch (e.kind) {
    case "connecting":
      $("practice-state").textContent = "Connecting to the brain…";
      break;
    case "label":
      $("practice-state").textContent = e.label;
      break;
    case "result":
      add(e.ok ? `${e.line} (planned, not done)` : `${e.line}: ${e.error || "failed"}`, !e.ok);
      break;
    case "say":
      $("practice-said").textContent = `“${e.text}”`;
      break;
    case "task":
      if (["done", "stopped", "failed"].includes(e.state)) {
        $("practice-state").textContent = e.state === "done" ? "Done. Nothing on your PC was touched." : `Ended: ${e.state}`;
        practiceTask = null;
      }
      break;
    case "note":
      add(e.text);
      break;
    case "ended":
      $("practice-state").textContent = `Ended: ${e.reason}`;
      practiceTask = null;
      break;
  }
});
listen("settings-changed", () => refresh());

refresh().then(() => {
  if (v.step === "permissions") renderChecks();
});
