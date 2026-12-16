"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const q = document.getElementById("q");
const note = document.getElementById("note");

listen("command-shown", () => {
  note.textContent = "";
  q.focus();
  q.select();
});

q.addEventListener("keydown", async (ev) => {
  if (ev.key === "Escape") {
    invoke("hide_window");
  } else if (ev.key === "Enter") {
    const text = q.value.trim();
    if (!text) return;
    try {
      await invoke("send_text", { text });
      q.value = "";
      invoke("hide_window");
    } catch (e) {
      note.textContent = String(e);
    }
  }
});
