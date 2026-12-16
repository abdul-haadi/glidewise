"use strict";
// The confirmation pill next to the companion: Allow or Cancel before the
// countdown ends; a timeout means no (the session enforces it too). While the
// pointer is on the pill the countdown holds, so there is time to read it.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
let confirm = null;
let pointerOn = false;

function tick() {
  if (!confirm || confirm.held) return;
  const left = Math.max(0, confirm.total - (performance.now() - confirm.start) / 1000);
  document.getElementById("fill").style.transform = `scaleX(${left / Math.max(confirm.full, 0.001)})`;
  if (left > 0) requestAnimationFrame(tick);
}

function showHeld(held) {
  document.getElementById("hint").textContent = held ? "Waiting for you" : "Point here to take your time";
  document.body.classList.toggle("held", held);
}

function answer(approved) {
  if (!confirm) return;
  invoke("answer_confirm", { id: confirm.id, approved });
  confirm = null;
}

function hold(on) {
  pointerOn = on;
  if (confirm) invoke("hold_confirm", { id: confirm.id, hold: on });
}

listen("session", ({ payload: e }) => {
  if (e.kind === "confirm") {
    confirm = { id: e.id, total: e.countdown, full: e.countdown, start: performance.now(), held: false };
    document.getElementById("summary").textContent = e.summary;
    showHeld(false);
    tick();
    // The pill can open right under the pointer: hold at once.
    if (pointerOn) hold(true);
  } else if (e.kind === "confirm_hold" && confirm && confirm.id === e.id) {
    confirm.held = e.held;
    showHeld(e.held);
    if (e.held) {
      document.getElementById("fill").style.transform = "scaleX(1)";
    } else {
      confirm.total = e.countdown;
      confirm.full = e.countdown;
      confirm.start = performance.now();
      tick();
    }
  } else if (e.kind === "confirm_done" && confirm && confirm.id === e.id) {
    confirm = null;
  }
});
document.body.addEventListener("mouseenter", () => hold(true));
document.body.addEventListener("mouseleave", () => hold(false));
document.getElementById("yes").addEventListener("click", () => answer(true));
document.getElementById("no").addEventListener("click", () => answer(false));
