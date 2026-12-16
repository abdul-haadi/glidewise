"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let view = null;
let task = null; // { id, title, state }
let steps = [];
let answer = "";
const recent = [];
let confirm = null; // { id, total, start }

const MODE_NAMES = { "dry-run": "Dry run", background: "Background", guide: "Guide", drive: "Drive" };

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

function dotClass(status) {
  return { running: "ok", external: "ok", starting: "warn", failed: "bad" }[status.state] || "";
}

function render() {
  if (!view) return;
  const s = view.settings;
  $("status-line").textContent =
    view.status.state === "failed" && view.status.detail ? view.status.detail : view.status_line;
  $("dot").className = "dot " + dotClass(view.status);
  // Mode: Drive is off until it is allowed in Settings; Demo only dry-runs.
  for (const b of $("modes").querySelectorAll("button")) {
    const m = b.dataset.mode;
    b.setAttribute("aria-checked", String(m === s.mode));
    b.classList.toggle("locked", m === "drive" && !s.drive_consent);
  }
  const scopeNote = view.effective_mode !== s.mode ? ` · runs as ${MODE_NAMES[view.effective_mode]}` : "";
  $("short").textContent = view.short + scopeNote;
  $("consent").hidden = !view.needs_consent;
  $("consent-text").textContent = view.disclosure;
  $("live").checked = view.live_on;
  $("live-name").textContent = `· ${view.live_name}`;
  $("footer").textContent = `Hold ${view.talk} to talk · ${view.shortcut} to type · Esc twice stops`;
  renderScope();
}

async function renderScope(refresh) {
  const sel = $("scope");
  const current = view.settings.private_app || "";
  if (refresh || !sel.options.length) {
    let apps = [];
    try {
      apps = await invoke("list_apps");
    } catch {}
    if (current && !apps.some((a) => a.toLowerCase() === current.toLowerCase())) apps.unshift(current);
    sel.replaceChildren(new Option("Full screen", ""));
    for (const a of apps) sel.add(new Option(`Only ${a}`, a));
  }
  sel.value = current;
}

function renderTask() {
  $("now").hidden = !task;
  if (!task) return;
  $("task-title").textContent = task.title || "Working";
  // A finished task shows how it ended; the brain's own label then is its
  // idle "Listening", which is about the brain, not this task.
  const ended = { done: "Done", stopped: "Stopped", failed: "Failed" }[task.state];
  $("task-state").textContent = ended || task.label || (task.state === "sent" ? "Sending…" : task.state) || "";
  $("stop").disabled = Boolean(ended);
  const ol = $("steps");
  ol.replaceChildren(
    ...steps.slice(-12).map((s) => {
      const li = document.createElement("li");
      li.textContent = s.text;
      if (s.cls) li.className = s.cls;
      return li;
    }),
  );
  ol.scrollTop = ol.scrollHeight;
}

function renderAnswer() {
  $("answer").hidden = !answer;
  $("answer-text").textContent = answer;
}

function renderRecent() {
  $("recent-box").hidden = !recent.length;
  $("recent").replaceChildren(
    ...recent.slice(0, 5).map((t) => {
      const li = document.createElement("li");
      const a = document.createElement("span");
      a.textContent = t.title;
      const b = document.createElement("span");
      b.className = "muted";
      b.textContent = t.state;
      li.append(a, b);
      return li;
    }),
  );
}

function step(text, cls) {
  steps.push({ text, cls });
  renderTask();
}

function tickConfirm() {
  if (!confirm || confirm.held) return;
  const left = Math.max(0, confirm.total - (performance.now() - confirm.start) / 1000);
  $("confirm-bar").style.transform = `scaleX(${left / confirm.total})`;
  if (left > 0) requestAnimationFrame(tickConfirm);
}

function answerConfirm(approved) {
  if (!confirm) return;
  invoke("answer_confirm", { id: confirm.id, approved });
}

async function refresh() {
  view = await call("popover_state");
  render();
}

// Session events from the app.
listen("session", ({ payload: e }) => {
  switch (e.kind) {
    case "connecting":
      $("status-line").textContent = "Connecting to the brain…";
      break;
    case "connected":
      $("status-line").textContent = `Connected · ${MODE_NAMES[e.mode] || e.mode} · ${e.scope}`;
      break;
    case "task":
      if (!task || task.id !== e.id) {
        // A task with no id yet is this one as typed, before the brain named it.
        if (task && task.id && task.title) recent.unshift({ title: task.title, state: task.state });
        steps = [];
        renderRecent();
      }
      task = { ...(task && task.id === e.id ? task : {}), id: e.id, title: e.title, state: e.state };
      if (e.state === "done") step("Done", "ok");
      renderTask();
      break;
    case "label":
      if (task) task.label = e.detail ? `${e.label}: ${e.detail}` : e.label;
      else task = { id: "", title: "", state: "", label: e.label };
      renderTask();
      break;
    case "result":
      {
        const what = e.line || "step";
        const shown = view && view.effective_mode === "dry-run" ? `${what} (planned)` : what;
        step(e.ok ? shown : `${what}: ${(e.error || "failed").replace(/^bad_command: /, "")}`, e.ok ? "ok" : "bad");
      }
      break;
    case "say":
      answer = e.text;
      $("answer-note").textContent = "";
      renderAnswer();
      break;
    case "confirm":
      confirm = { id: e.id, total: e.countdown, start: performance.now() };
      $("confirm-summary").textContent = e.summary;
      $("confirm").hidden = false;
      $("confirm-yes").focus();
      tickConfirm();
      break;
    case "confirm_hold":
      // The pointer is on the card: the countdown waits for the user.
      if (confirm && confirm.id === e.id) {
        confirm.held = e.held;
        if (e.held) {
          $("confirm-bar").style.transform = "scaleX(1)";
        } else {
          Object.assign(confirm, { total: e.countdown, start: performance.now() });
          tickConfirm();
        }
      }
      break;
    case "confirm_done":
      if (confirm && confirm.id === e.id) {
        confirm = null;
        $("confirm").hidden = true;
        step(e.approved ? "Allowed" : e.timed_out ? "Not allowed (no answer in time)" : "Cancelled", e.approved ? "ok" : "bad");
      }
      break;
    case "note":
      step(e.text);
      break;
    case "transcript":
      addTranscript(e.role, e.text, e.last);
      break;
    case "live_state":
      $("live").checked = e.on;
      if (!e.on && e.error) showError(`Live stopped: ${e.error}`);
      break;
    case "stopped":
      if (task) task.state = "stopped";
      step(e.why, "bad");
      break;
    case "ended":
      $("status-line").textContent = `Disconnected: ${e.reason}`;
      if (task && !["done", "stopped"].includes(task.state)) step(`Session ended: ${e.reason}`, "bad");
      break;
  }
});

listen("brain-status", () => refresh());
listen("settings-changed", () => refresh());
listen("needs-consent", () => refresh());
listen("popover-shown", () => {
  refresh().then(() => renderScope(true));
  $("text").focus();
});

$("ask").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const text = $("text").value.trim();
  if (!text) return;
  try {
    await call("send_text", { text });
    $("text").value = "";
    task = { id: "", title: text, state: "sent" };
    steps = [];
    answer = "";
    renderAnswer();
    renderTask();
  } catch {}
});
$("text").addEventListener("keydown", (ev) => {
  if (ev.key === "Enter" && !ev.shiftKey) {
    ev.preventDefault();
    $("ask").requestSubmit();
  }
});
$("stop").addEventListener("click", () => call("stop_task"));
for (const [ev, on] of [["mouseenter", true], ["mouseleave", false]]) {
  $("confirm").addEventListener(ev, () => confirm && invoke("hold_confirm", { id: confirm.id, hold: on }));
}
$("confirm-yes").addEventListener("click", () => answerConfirm(true));
$("confirm-no").addEventListener("click", () => answerConfirm(false));
$("gear").addEventListener("click", () => call("open_settings"));
$("history").addEventListener("click", () => call("open_history"));
let liveConsent = false;
$("live").addEventListener("change", async (ev) => {
  try {
    const on = await call("live_set", { on: ev.target.checked });
    ev.target.checked = on;
    if (on) $("transcript").replaceChildren();
  } catch (e) {
    ev.target.checked = false;
    if (String(e).includes("Accept that first")) {
      // Ask in place: the disclosure, naming the Live model's company.
      liveConsent = true;
      showError("");
      $("consent-text").textContent = String(e).replace(" Accept that first.", "");
      $("consent").hidden = false;
    }
  }
});
listen("live", ({ payload: on }) => {
  $("live").checked = on;
  $("transcript").hidden = !on && !$("transcript").childElementCount;
});
function addTranscript(role, text, last) {
  const box = $("transcript");
  box.hidden = false;
  let p = box.lastElementChild;
  if (!p || p.dataset.done === "1" || p.dataset.role !== role) {
    p = document.createElement("p");
    p.dataset.role = role;
    p.className = role;
    box.append(p);
  }
  p.textContent = (role === "agent" ? "Glidewise: " : "You: ") + text;
  if (last) p.dataset.done = "1";
  while (box.childElementCount > 12) box.firstElementChild.remove();
  box.scrollTop = box.scrollHeight;
}
$("consent-settings").addEventListener("click", () => call("open_settings"));
$("consent-accept").addEventListener("click", async () => {
  if (liveConsent) {
    liveConsent = false;
    await call("accept_live_consent");
    await refresh();
    $("live").checked = true;
    $("live").dispatchEvent(new Event("change"));
    return;
  }
  await call("accept_consent");
  await refresh();
});
$("modes").addEventListener("click", async (ev) => {
  const b = ev.target.closest("button[data-mode]");
  if (b && b.dataset.mode === "drive" && !view.settings.drive_consent) {
    showError("Drive moves your real mouse and keyboard. Turn it on in Settings > Safety > Allow Drive mode.");
    return;
  }
  if (!b || b.disabled) return;
  view.settings = await call("set_mode", { mode: b.dataset.mode });
  await refresh();
});
$("scope").addEventListener("change", async (ev) => {
  await call("set_private", { name: ev.target.value });
  await refresh();
});
$("copy").addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(answer);
    $("answer-note").textContent = "Copied";
  } catch {
    $("answer-note").textContent = "Could not copy";
  }
});
$("insert").addEventListener("click", async () => {
  try {
    await call("insert_answer", { text: answer });
    $("answer-note").textContent = view && view.effective_mode === "dry-run" ? "Dry run: planned, nothing typed" : "Inserting";
  } catch {}
});
document.addEventListener("keydown", (ev) => {
  if (ev.key === "Escape" && !confirm) invoke("hide_window");
});

refresh();
