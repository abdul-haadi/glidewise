"use strict";
// One overlay per monitor: the companion (follows the pointer, flies to where
// a line is about to act, shows the label and what Glidewise says) and the
// model's drawings. Click-through and kept out of screen capture by the app.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const canvas = document.getElementById("c");
const ctx = canvas.getContext("2d");
let geo = { x: 0, y: 0, scale: 1, show_buddy: true };

// ---- companion state
const STATE_COLORS = { idle: "#0a84ff", listening: "#ff453a", thinking: "#bf5af2", working: "#0a84ff", waiting: "#ff9f0a", paused: "#98989d", error: "#ff453a", done: "#30d158" };
const buddy = { x: -100, y: -100, tx: -100, ty: -100, state: "idle", label: "", labelUntil: 0, bubble: "", bubbleUntil: 0, target: null, visible: false, lastMove: 0 };
let pointer = null; // global physical pixels

// ---- drawings
const drawings = []; // { id, d (parsed), geom, born, keep, color, width }
const FADE_MS = 6000;
const MAX_DRAWINGS = 24;
const MAX_KEPT = 8;

function resize() {
  const dpr = window.devicePixelRatio || 1;
  canvas.width = Math.round(innerWidth * dpr);
  canvas.height = Math.round(innerHeight * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
}
addEventListener("resize", resize);
resize();

/** Global physical pixels -> this overlay's CSS pixels. */
function local(gx, gy) {
  return [(gx - geo.x) / geo.scale, (gy - geo.y) / geo.scale];
}

function onThisMonitor(gx, gy) {
  const [x, y] = local(gx, gy);
  return x >= -40 && y >= -40 && x <= innerWidth + 40 && y <= innerHeight + 40;
}

// ---- events
listen("pointer", ({ payload: [x, y] }) => {
  pointer = [x, y];
  buddy.lastMove = performance.now();
});

function setState(state, label) {
  buddy.state = state;
  if (label !== undefined) {
    buddy.label = label;
    buddy.labelUntil = performance.now() + 4000;
  }
}

listen("talk", ({ payload: t }) => {
  if (t.state === "listening") setState("listening", "Listening");
  else if (t.state === "transcribing") setState("thinking", "Thinking");
  else if (t.state === "error") setState("error", t.message.slice(0, 40));
});

listen("session", ({ payload: e }) => {
  switch (e.kind) {
    case "label": {
      const map = { Thinking: "thinking", Working: "working", Listening: "idle", Paused: "paused", Waiting: "waiting" };
      setState(map[e.label] || "working", e.label === "Listening" ? "" : e.label);
      if (e.label === "Listening" || e.label === "Paused") buddy.target = null;
      break;
    }
    case "preview":
      if (e.withdrawn) buddy.target = null;
      else if (onThisMonitor(e.x, e.y) || buddy.visible) buddy.target = [e.x, e.y];
      break;
    case "confirm":
      setState("waiting", "Waiting for you");
      break;
    case "say":
      buddy.bubble = e.text;
      buddy.bubbleUntil = performance.now() + Math.min(12000, 3000 + e.text.length * 60);
      break;
    case "task":
      if (e.state === "done") { setState("done", "Done"); buddy.target = null; }
      if (e.state === "stopped" || e.state === "failed") { setState("paused", "Stopped"); buddy.target = null; }
      break;
    case "stopped":
      setState("paused", "Stopped");
      buddy.target = null;
      break;
    case "note":
      setState("error", e.text.slice(0, 40));
      break;
    case "draw":
      addDrawing(e);
      break;
    case "ended":
      buddy.target = null;
      setState("idle", "");
      break;
  }
});

listen("clear-drawings", () => {
  drawings.length = 0;
});

// ---- drawings: frame pixels -> global -> local
function toGlobal(e, x, y) {
  const [rx, ry, rw, rh] = e.region;
  return [rx + (x * rw) / e.frame[0], ry + (y * rh) / e.frame[1]];
}

function addDrawing(e) {
  const d = parseDraw(e.line);
  if (!d) return;
  if (d.verb === "clear") { drawings.length = 0; return; }
  if (d.verb === "erase") {
    if (d.eraseId) removeWhere((x) => x.id === d.eraseId);
    else if (d.nums.length >= 4) {
      const [a, b] = [toGlobal(e, d.nums[0], d.nums[1]), toGlobal(e, d.nums[0] + d.nums[2], d.nums[1] + d.nums[3])];
      removeWhere((x) => x.cx >= a[0] && x.cx <= b[0] && x.cy >= a[1] && x.cy <= b[1]);
    }
    return;
  }
  const s = e.region[2] / e.frame[0] / geo.scale; // frame px -> CSS px
  const P = (x, y) => local(...toGlobal(e, x, y));
  const el = e.element ? [...local(e.element[0], e.element[1]), e.element[2] / geo.scale, e.element[3] / geo.scale] : null;
  const n = d.nums;
  const g = {};
  switch (d.verb) {
    case "box": case "highlight": case "ellipse":
      if (el) g.rect = el; else if (n.length >= 4) g.rect = [...P(n[0], n[1]), n[2] * s, n[3] * s]; else return;
      break;
    case "circle":
      if (el) { g.c = [el[0] + el[2] / 2, el[1] + el[3] / 2]; g.r = Math.max(el[2], el[3]) / 2 + 6; }
      else if (n.length >= 3) { g.c = P(n[0], n[1]); g.r = n[2] * s; } else return;
      break;
    case "line": case "arrow":
      if (el && d.verb === "arrow") {
        const end = [el[0] - 6, el[1] + el[3] / 2];
        g.pts = [[end[0] - 90, end[1] - 50], end];
      } else if (n.length >= 4) g.pts = [P(n[0], n[1]), P(n[2], n[3])];
      else return;
      break;
    case "stroke":
      if (n.length < 4) return;
      g.pts = [];
      for (let i = 0; i + 1 < n.length && g.pts.length < 48; i += 2) g.pts.push(P(n[i], n[i + 1]));
      break;
    case "pen": case "marker": {
      if (n.length < 4) return;
      let [x, y] = [n[0], n[1]];
      g.pts = [P(x, y)];
      for (let i = 2; i + 1 < n.length && g.pts.length <= 64; i += 2) { x += n[i]; y += n[i + 1]; g.pts.push(P(x, y)); }
      break;
    }
    case "step":
      g.k = String(Math.max(1, Math.min(99, n[0] || 1)));
      if (el) g.c = [el[0] - 16, el[1] + el[3] / 2];
      else if (n.length >= 3) g.c = P(n[1], n[2]); else return;
      break;
    case "point": case "label": case "card": case "text": case "answer":
      if (el) g.at = d.verb === "point" ? [el[0] + el[2] / 2, el[1] + el[3] / 2] : [el[0] + el[2] + 8, el[1]];
      else if (n.length >= 2) g.at = P(n[0], n[1]);
      else if (d.verb === "answer") g.at = [innerWidth - 440, 80];
      else return;
      break;
  }
  const center = g.rect ? [g.rect[0] + g.rect[2] / 2, g.rect[1] + g.rect[3] / 2] : g.c || g.at || (g.pts && g.pts[0]);
  const [gcx, gcy] = [center[0] * geo.scale + geo.x, center[1] * geo.scale + geo.y];
  if (!onThisMonitor(gcx, gcy)) return; // another monitor's overlay draws it
  if (d.id) removeWhere((x) => x.id === d.id); // a later line with the same id replaces it
  const length = g.pts ? g.pts.reduce((a, p, i) => (i ? a + Math.hypot(p[0] - g.pts[i - 1][0], p[1] - g.pts[i - 1][1]) : 0), 0) : 0;
  drawings.push({
    id: d.id, d, g, born: performance.now(), keep: d.keep || d.verb === "answer",
    color: d.color || (d.verb === "marker" ? "#ffd60a" : d.verb === "highlight" ? COLORS.yellow : DEFAULT_COLOR),
    width: d.width || (d.verb === "marker" ? 14 : 3), cx: gcx, cy: gcy, length,
    speed: d.speed || 800,
  });
  // Limits: 24 on screen (the oldest not kept goes first), 8 kept.
  while (drawings.filter((x) => x.keep).length > MAX_KEPT) drawings.splice(drawings.findIndex((x) => x.keep), 1);
  while (drawings.length > MAX_DRAWINGS) {
    const i = drawings.findIndex((x) => !x.keep);
    drawings.splice(i < 0 ? 0 : i, 1);
  }
}

function removeWhere(f) {
  for (let i = drawings.length - 1; i >= 0; i--) if (f(drawings[i])) drawings.splice(i, 1);
}

// ---- rendering
function roundRect(x, y, w, h, r) {
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, r);
}

function tag(text, x, y, color, opts = {}) {
  if (!text) return;
  ctx.font = `${opts.size || 13}px "Segoe UI Variable Text", "Segoe UI", sans-serif`;
  const lines = String(text).split("\n");
  const maxW = opts.maxWidth || 280;
  const wrapped = [];
  for (const l of lines) {
    let cur = "";
    for (const word of l.split(" ")) {
      const t = cur ? cur + " " + word : word;
      if (ctx.measureText(t).width > maxW && cur) { wrapped.push(cur); cur = word; } else cur = t;
    }
    wrapped.push(cur);
  }
  const lh = (opts.size || 13) + 5;
  const w = Math.min(maxW, Math.max(...wrapped.map((l) => ctx.measureText(l).width))) + 16;
  const h = wrapped.length * lh + 10;
  ctx.shadowColor = "rgba(0,0,0,0.25)";
  ctx.shadowBlur = 8;
  ctx.fillStyle = opts.glass ? "rgba(32,32,36,0.88)" : color;
  roundRect(x, y, w, h, opts.glass ? 10 : 7);
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.fillStyle = opts.glass ? "#fff" : "#fff";
  wrapped.forEach((l, i) => ctx.fillText(l, x + 8, y + 5 + lh * (i + 0.75)));
  return [w, h];
}

function arrowHead(from, to, color, width) {
  const a = Math.atan2(to[1] - from[1], to[0] - from[0]);
  const L = 10 + width * 2;
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.moveTo(to[0], to[1]);
  ctx.lineTo(to[0] - L * Math.cos(a - 0.45), to[1] - L * Math.sin(a - 0.45));
  ctx.lineTo(to[0] - L * Math.cos(a + 0.45), to[1] - L * Math.sin(a + 0.45));
  ctx.closePath();
  ctx.fill();
}

function smoothPath(pts, upto) {
  ctx.beginPath();
  ctx.moveTo(pts[0][0], pts[0][1]);
  let drawn = 0;
  for (let i = 1; i < pts.length; i++) {
    const seg = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
    if (upto !== undefined && drawn + seg > upto) {
      const f = (upto - drawn) / seg;
      ctx.lineTo(pts[i - 1][0] + (pts[i][0] - pts[i - 1][0]) * f, pts[i - 1][1] + (pts[i][1] - pts[i - 1][1]) * f);
      return;
    }
    drawn += seg;
    const mid = [(pts[i - 1][0] + pts[i][0]) / 2, (pts[i - 1][1] + pts[i][1]) / 2];
    ctx.quadraticCurveTo(pts[i - 1][0], pts[i - 1][1], mid[0], mid[1]);
    if (i === pts.length - 1) ctx.lineTo(pts[i][0], pts[i][1]);
  }
}

function drawOne(x, now) {
  const age = now - x.born;
  const alpha = x.keep ? 1 : Math.max(0, Math.min(1, (FADE_MS - age) / 800));
  if (alpha <= 0) return false;
  const { d, g, color, width } = x;
  ctx.globalAlpha = alpha;
  ctx.strokeStyle = color;
  ctx.lineWidth = width;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  switch (d.verb) {
    case "box": case "highlight": {
      const [rx, ry, rw, rh] = g.rect;
      if (d.verb === "highlight") { ctx.fillStyle = color + "40"; roundRect(rx, ry, rw, rh, 6); ctx.fill(); }
      roundRect(rx - 3, ry - 3, rw + 6, rh + 6, 8);
      ctx.stroke();
      tag(d.text, rx - 3, ry - 30, color);
      break;
    }
    case "ellipse": {
      const [rx, ry, rw, rh] = g.rect;
      ctx.beginPath();
      ctx.ellipse(rx + rw / 2, ry + rh / 2, rw / 2 + 4, rh / 2 + 4, 0, 0, Math.PI * 2);
      ctx.stroke();
      tag(d.text, rx, ry - 30, color);
      break;
    }
    case "circle":
      ctx.beginPath();
      ctx.arc(g.c[0], g.c[1], g.r, 0, Math.PI * 2);
      ctx.stroke();
      tag(d.text, g.c[0] + g.r + 6, g.c[1] - 12, color);
      break;
    case "line": case "arrow": {
      const [a, b] = g.pts;
      ctx.beginPath();
      ctx.moveTo(a[0], a[1]);
      let from = a;
      if (d.verb === "arrow" && !d.straight) {
        const mx = (a[0] + b[0]) / 2, my = (a[1] + b[1]) / 2;
        const len = Math.hypot(b[0] - a[0], b[1] - a[1]);
        const c = [mx - ((b[1] - a[1]) / len) * len * 0.18, my + ((b[0] - a[0]) / len) * len * 0.18];
        ctx.quadraticCurveTo(c[0], c[1], b[0], b[1]);
        from = c;
      } else ctx.lineTo(b[0], b[1]);
      ctx.stroke();
      if (d.verb === "arrow") arrowHead(from, b, color, width);
      tag(d.text, a[0] - 10, a[1] - 32, color);
      break;
    }
    case "stroke": case "pen": case "marker": {
      const animated = d.verb !== "stroke";
      const upto = animated ? (age / 1000) * x.speed : undefined;
      if (d.verb === "marker") ctx.globalAlpha = alpha * 0.45;
      smoothPath(g.pts, upto);
      ctx.stroke();
      break;
    }
    case "step": {
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.arc(g.c[0], g.c[1], 14, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = "#fff";
      ctx.font = 'bold 14px "Segoe UI", sans-serif';
      ctx.textAlign = "center";
      ctx.fillText(g.k, g.c[0], g.c[1] + 5);
      ctx.textAlign = "start";
      tag(d.text, g.c[0] + 20, g.c[1] - 13, color);
      break;
    }
    case "point": {
      const pulse = 10 + 6 * Math.sin(age / 180);
      ctx.beginPath();
      ctx.arc(g.at[0], g.at[1], pulse, 0, Math.PI * 2);
      ctx.stroke();
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.arc(g.at[0], g.at[1], 4, 0, Math.PI * 2);
      ctx.fill();
      tag(d.text, g.at[0] + 20, g.at[1] - 12, color);
      break;
    }
    case "label":
      tag(d.text || "", g.at[0], g.at[1], color);
      break;
    case "text":
      ctx.fillStyle = color;
      ctx.font = '16px "Segoe UI", sans-serif';
      ctx.shadowColor = "rgba(0,0,0,0.6)";
      ctx.shadowBlur = 4;
      ctx.fillText(d.text || "", g.at[0], g.at[1]);
      ctx.shadowBlur = 0;
      break;
    case "card":
      tag(d.text || "", g.at[0], g.at[1], color, { glass: true, maxWidth: 320, size: 14 });
      break;
    case "answer":
      tag(d.text || "", g.at[0], g.at[1], color, { glass: true, maxWidth: 400, size: 14 });
      break;
  }
  ctx.globalAlpha = 1;
  return true;
}

function drawBuddy(now) {
  if (!geo.show_buddy) return;
  // Where it heads: the line's target while the gate decides, else next to the pointer.
  const target = buddy.target || (pointer ? [pointer[0] + 18 * geo.scale, pointer[1] + 18 * geo.scale] : null);
  if (!target) return;
  const [tx, ty] = local(target[0], target[1]);
  const here = target && onThisMonitor(target[0], target[1]);
  if (!here) { buddy.visible = false; return; }
  if (!buddy.visible) { buddy.x = tx; buddy.y = ty; buddy.visible = true; }
  // A spring: quick but smooth; flights to a target are a little slower.
  const k = buddy.target ? 0.16 : 0.35;
  buddy.x += (tx - buddy.x) * k;
  buddy.y += (ty - buddy.y) * k;
  const color = STATE_COLORS[buddy.state] || STATE_COLORS.idle;
  const busy = ["thinking", "working", "listening", "waiting"].includes(buddy.state);
  const r = 9 + (busy ? 1.5 * Math.sin(now / 160) : 0);
  ctx.shadowColor = "rgba(0,0,0,0.35)";
  ctx.shadowBlur = 10;
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.arc(buddy.x, buddy.y, r, 0, Math.PI * 2);
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.strokeStyle = "rgba(255,255,255,0.9)";
  ctx.lineWidth = 2;
  ctx.stroke();
  if (buddy.target) {
    // Where it will act: a ring at the point.
    const [px, py] = local(buddy.target[0], buddy.target[1]);
    ctx.strokeStyle = color;
    ctx.globalAlpha = 0.6;
    ctx.beginPath();
    ctx.arc(px, py, 16 + 3 * Math.sin(now / 150), 0, Math.PI * 2);
    ctx.stroke();
    ctx.globalAlpha = 1;
  }
  if (buddy.label && now < buddy.labelUntil + (busy ? 1e9 : 0)) tag(buddy.label, buddy.x + 16, buddy.y - 10, color, { size: 12 });
  if (buddy.bubble && now < buddy.bubbleUntil) tag(buddy.bubble, buddy.x + 16, buddy.y + 16, color, { glass: true, maxWidth: 300 });
}

function frame(now) {
  ctx.clearRect(0, 0, innerWidth, innerHeight);
  for (let i = drawings.length - 1; i >= 0; i--) if (!drawOne(drawings[i], now)) drawings.splice(i, 1);
  drawBuddy(now);
  requestAnimationFrame(frame);
}

invoke("overlay_geometry").then((g) => {
  geo = g;
  requestAnimationFrame(frame);
});
listen("settings-changed", ({ payload: s }) => {
  geo.show_buddy = s.show_buddy;
});
