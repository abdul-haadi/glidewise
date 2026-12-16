"use strict";
// History: tasks by day, each line with its six clocks (See, Send, Think,
// Act, App, Check), Replay as a dry run, Copy log.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
let tasks = [];
let selected = null;

function day(ts) {
  const d = new Date(ts * 1000);
  const today = new Date();
  const y = new Date();
  y.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === y.toDateString()) return "Yesterday";
  return "Earlier";
}

function time(ts) {
  return new Date(ts * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function renderList() {
  const term = $("q").value.trim().toLowerCase();
  const shown = tasks.filter((t) => !term || t.title.toLowerCase().includes(term));
  const box = $("list");
  box.replaceChildren();
  let last = null;
  for (const t of shown) {
    const g = day(t.started);
    if (g !== last) {
      const h = document.createElement("h3");
      h.textContent = g;
      box.append(h);
      last = g;
    }
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("aria-current", String(t.id === selected));
    const title = document.createElement("div");
    title.textContent = t.title || "(untitled)";
    const meta = document.createElement("div");
    meta.className = "meta";
    meta.textContent = `${time(t.started)} · ${t.state} · ${t.mode || "?"} · ${t.steps.length} steps`;
    b.append(title, meta);
    b.addEventListener("click", () => {
      selected = t.id;
      renderList();
      renderDetail();
    });
    box.append(b);
  }
  if (!shown.length) box.innerHTML = `<p class="muted small" style="padding: 8px">${term ? "No tasks match your search." : "No tasks yet."}</p>`;
}

function renderDetail() {
  const t = tasks.find((x) => x.id === selected) || tasks[0];
  const m = $("detail");
  if (!t) {
    m.innerHTML = '<p class="muted">No tasks yet.</p>';
    return;
  }
  selected = t.id;
  m.replaceChildren();
  const h = document.createElement("h1");
  h.textContent = t.title || "(untitled)";
  const meta = document.createElement("p");
  meta.className = "muted small";
  const dur = t.ended ? `${Math.max(0, t.ended - t.started)} s` : "running";
  meta.textContent = `${new Date(t.started * 1000).toLocaleString()} · ${t.state} · ${t.mode} · ${dur}${t.origin ? " · started by " + t.origin : ""}`;
  const acts = document.createElement("div");
  acts.className = "acts";
  const replay = document.createElement("button");
  replay.type = "button";
  replay.textContent = "Replay (dry run)";
  replay.title = "Plans it again on your screen now; nothing is clicked or typed";
  replay.addEventListener("click", async () => {
    try {
      await invoke("history_replay", { id: t.id });
      replay.textContent = "Replaying…";
    } catch (e) {
      replay.textContent = String(e);
    }
  });
  const copy = document.createElement("button");
  copy.type = "button";
  copy.textContent = "Copy log";
  copy.addEventListener("click", async () => {
    const text = await invoke("history_log", { id: t.id });
    try {
      await navigator.clipboard.writeText(text || "");
      copy.textContent = "Copied";
    } catch {
      copy.textContent = "Could not copy";
    }
  });
  acts.append(replay, copy);
  m.append(h, meta, acts);
  for (const n of t.notes || []) {
    const p = document.createElement("p");
    p.className = "small";
    p.textContent = n;
    m.append(p);
  }
  for (const s of t.said || []) {
    const d = document.createElement("div");
    d.className = "said";
    d.textContent = s;
    m.append(d);
  }
  if (t.steps.length) {
    const table = document.createElement("table");
    table.innerHTML = "<thead><tr><th>Line</th><th>See</th><th>Send</th><th>Think</th><th>Act</th><th>App</th><th>Check</th></tr></thead>";
    const body = document.createElement("tbody");
    const ms = (v) => (v === null || v === undefined ? "–" : `${Math.round(v)} ms`);
    for (const s of t.steps) {
      const tr = document.createElement("tr");
      const line = document.createElement("td");
      line.className = "line" + (s.ok ? "" : " bad");
      line.textContent = s.line + (s.error ? `  (${s.error.replace(/^bad_command: /, "")})` : s.via ? `  · ${s.via}` : "");
      tr.append(line);
      for (const v of [s.see, s.send, s.think, s.act, s.app, s.check]) {
        const td = document.createElement("td");
        td.className = "num";
        td.textContent = ms(v);
        tr.append(td);
      }
      body.append(tr);
    }
    table.append(body);
    m.append(table);
  } else {
    const p = document.createElement("p");
    p.className = "muted";
    p.textContent = "No actions in this task.";
    m.append(p);
  }
}

async function refresh() {
  tasks = await invoke("history_list");
  renderList();
  renderDetail();
}

$("q").addEventListener("input", renderList);
$("clear").addEventListener("click", async () => {
  if (!confirm("Remove every task from History? This cannot be undone.")) return;
  await invoke("history_clear");
  selected = null;
  refresh();
});
let pending = null;
listen("session", ({ payload: e }) => {
  if (!["task", "result", "clock"].includes(e.kind)) return;
  clearTimeout(pending);
  pending = setTimeout(refresh, 400);
});
refresh();
