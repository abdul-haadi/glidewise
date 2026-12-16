"use strict";
// Settings > Live (model) and Privacy (memory, notes for one app).
// Uses state, call, invoke, $, render and showError from settings.js.
const LIVE_CHOICES = [
  ["gemini-live:gemini-4-live", "Gemini Live (Google)"],
  ["openai-realtime:gpt-realtime-2.1", "OpenAI Realtime"],
];

async function savePrivacy(patch) {
  state.settings = await call("save_settings", { settings: { ...state.settings, ...patch } });
  render();
  renderPrivacy();
}

async function renderMemory() {
  const m = await invoke("memory_get");
  $("memory-on").checked = m.on;
  const list = $("memory-list");
  list.replaceChildren();
  const add = (label, entries) => {
    for (const e of entries) {
      const li = document.createElement("li");
      li.textContent = `${label}: ${e.text}`;
      list.append(li);
    }
  };
  add("Preference", m.contents.preferences || []);
  add("Task", m.contents.tasks || []);
  if (!list.childElementCount) {
    const li = document.createElement("li");
    li.className = "muted";
    li.textContent = "Nothing yet.";
    list.append(li);
  }
}

async function renderNotes(answer) {
  const status = $("notes-status");
  let a = answer;
  if (!a) {
    status.textContent = "Reading notes…";
    try {
      a = await invoke("notes_list");
    } catch (e) {
      status.textContent = String(e);
      return;
    }
  }
  status.textContent = a.ok ? (a.enabled ? "" : "Notes are off in the brain's config, so they are not sent.") : a.error || "";
  const box = $("notes-list");
  box.replaceChildren();
  const apps = Object.keys(a.apps || {}).sort((x, y) => x.localeCompare(y));
  for (const app of apps) {
    const row = document.createElement("div");
    row.className = "model";
    const text = document.createElement("span");
    text.textContent = `${app}: ${a.apps[app].join(" · ")}`;
    const rm = document.createElement("button");
    rm.type = "button";
    rm.textContent = "Remove";
    rm.addEventListener("click", async () => renderNotes(await call("notes_remove", { appName: app })));
    row.append(text, rm);
    box.append(row);
  }
  if (!apps.length) {
    const p = document.createElement("p");
    p.className = "muted";
    p.textContent = "No notes yet.";
    box.append(p);
  }
}

async function renderNoteApps() {
  const sel = $("note-app");
  const apps = await invoke("list_apps").catch(() => []);
  sel.replaceChildren(new Option("Pick an app", ""));
  for (const a of apps) sel.add(new Option(a, a));
}

function renderLive() {
  const sel = $("live-provider");
  if (!sel.options.length) for (const [id, name] of LIVE_CHOICES) sel.add(new Option(name, id));
  sel.value = state.settings.live_provider;
}

function renderPrivacy() {
  if (!state) return;
  renderLive();
  renderMemory();
}

let notesShown = false;
const previousAfter = window.afterRefresh;
window.afterRefresh = () => {
  if (previousAfter) previousAfter();
  renderPrivacy();
  if (!notesShown) {
    notesShown = true;
    renderNotes();
    renderNoteApps();
  }
};

$("live-provider").addEventListener("change", (e) => savePrivacy({ live_provider: e.target.value }));
$("memory-on").addEventListener("change", (e) => savePrivacy({ memory_on: e.target.checked }));
$("memory-clear").addEventListener("click", async () => {
  if (!confirm("Forget every remembered task and preference? This cannot be undone.")) return;
  await call("memory_clear");
  renderMemory();
});
$("note-add").addEventListener("click", async () => {
  const app = $("note-app").value;
  const note = $("note-text").value.trim();
  if (!app || !note) {
    $("notes-status").textContent = "Pick an app and type a note.";
    return;
  }
  const a = await call("notes_add", { appName: app, note });
  if (a.ok) $("note-text").value = "";
  renderNotes(a);
});
