"use strict";
// The listening pill: what push to talk is doing, then the task's progress
// for a moment. Hides itself a few seconds after the task settles.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const mic = document.getElementById("mic");
const text = document.getElementById("text");
const meter = document.getElementById("meter");
const level = document.getElementById("level");
let hideTimer = null;
let following = false;

function show(msg, cls, withMeter) {
  clearTimeout(hideTimer);
  text.textContent = msg;
  mic.className = "mic " + (cls || "");
  meter.hidden = !withMeter;
}

function hideSoon(ms) {
  clearTimeout(hideTimer);
  hideTimer = setTimeout(() => {
    following = false;
    invoke("hide_window");
  }, ms);
}

listen("talk", ({ payload: t }) => {
  if (t.state === "listening") {
    following = true;
    show("Listening… release to send", "live", true);
    level.style.transform = `scaleX(${Math.min(1, t.level * 6)})`;
  } else if (t.state === "transcribing") {
    show("Turning your voice into text…", "busy", false);
    hideSoon(20000);
  } else if (t.state === "error") {
    following = false;
    show(t.message, "", false);
    hideSoon(5000);
  }
});

listen("session", ({ payload: e }) => {
  if (!following) return;
  switch (e.kind) {
    case "task":
      if (["done", "stopped", "failed"].includes(e.state)) {
        show(e.state === "done" ? `Done: ${e.title}` : `Ended: ${e.title}`, e.state === "done" ? "ok" : "", false);
        hideSoon(3000);
      } else {
        show(e.title, "busy", false);
        hideSoon(30000);
      }
      break;
    case "label":
      if (e.label !== "Listening" && e.label !== "Paused") show(e.label, "busy", false);
      break;
    case "say":
      show(e.text, "ok", false);
      hideSoon(6000);
      break;
    case "note":
      show(e.text, "", false);
      hideSoon(5000);
      break;
    case "stopped":
      show("Stopped", "", false);
      hideSoon(2500);
      break;
  }
});
