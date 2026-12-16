"use strict";
// The x-draw line grammar (protocol/freefall-protocol.v1.json "x-draw"):
// verb, numbers or #N, quoted text, and options (@id, color=, a bare color
// name, keep, width=, speed=, straight). Pure: tested in draw-parse.test.js.

const COLORS = {
  red: "#ff453a", orange: "#ff9f0a", yellow: "#ffd60a", green: "#30d158", mint: "#63e6e2", teal: "#40c8e0",
  cyan: "#64d2ff", blue: "#0a84ff", indigo: "#5e5ce6", purple: "#bf5af2", pink: "#ff375f", brown: "#ac8e68",
  gray: "#98989d", white: "#ffffff", black: "#1c1c1e",
};
const DEFAULT_COLOR = COLORS.blue;
const VERBS = ["point", "box", "highlight", "circle", "ellipse", "line", "arrow", "stroke", "step", "label", "card", "text", "pen", "marker", "erase", "clear", "answer"];

function tokenize(rest) {
  const out = [];
  let i = 0;
  while (i < rest.length) {
    const c = rest[i];
    if (/[\s,]/.test(c)) { i++; continue; }
    if (c === '"') {
      let s = "";
      i++;
      while (i < rest.length && rest[i] !== '"') {
        if (rest[i] === "\\" && i + 1 < rest.length) {
          const n = rest[i + 1];
          s += n === "n" ? "\n" : n;
          i += 2;
        } else s += rest[i++];
      }
      i++;
      out.push({ quoted: s });
      continue;
    }
    let t = "";
    while (i < rest.length && !/[\s,]/.test(rest[i])) t += rest[i++];
    out.push({ word: t });
  }
  return out;
}

function parseColor(v) {
  if (!v) return null;
  const k = v.toLowerCase();
  if (COLORS[k]) return COLORS[k];
  if (/^#([0-9a-f]{6}|[0-9a-f]{8})$/i.test(v)) return v;
  return null;
}

/// One draw line -> { verb, nums, element, text, id, color, keep, width, speed, straight } or null.
function parseDraw(line) {
  const m = line.trim().match(/^(\S+)\s*(.*)$/s);
  if (!m) return null;
  const verb = m[1].toLowerCase();
  if (!VERBS.includes(verb)) return null;
  const d = { verb, nums: [], element: null, text: null, id: null, color: null, keep: false, width: null, speed: null, straight: false, eraseId: null };
  for (const t of tokenize(m[2])) {
    if (t.quoted !== undefined) { d.text = (d.text === null ? "" : d.text + " ") + t.quoted; continue; }
    const w = t.word;
    if (/^#\d+$/.test(w)) d.element = Number(w.slice(1));
    else if (/^@[A-Za-z0-9_-]{1,24}$/.test(w)) { if (verb === "erase") d.eraseId = w.slice(1); else d.id = w.slice(1); }
    else if (/^-?\d+(\.\d+)?$/.test(w)) d.nums.push(Number(w));
    else if (w.toLowerCase() === "keep") d.keep = true;
    else if (w.toLowerCase() === "straight") d.straight = true;
    else if (/^color=/i.test(w)) d.color = parseColor(w.slice(6));
    else if (/^width=/i.test(w)) d.width = Math.max(1, Math.min(24, Number(w.slice(6)) || 3));
    else if (/^speed=/i.test(w)) {
      const v = w.slice(6).toLowerCase();
      d.speed = { slow: 300, normal: 800, fast: 2000 }[v] || Math.max(50, Math.min(4000, Number(v) || 800));
    } else if (/^icon=/i.test(w)) { /* SF Symbols: macOS only */ }
    else if (parseColor(w)) d.color = parseColor(w);
  }
  if (d.text !== null) d.text = d.text.slice(0, verb === "answer" ? 4000 : verb === "card" ? 600 : 120);
  return d;
}

if (typeof module !== "undefined") module.exports = { parseDraw, tokenize, parseColor, COLORS, DEFAULT_COLOR };
