"use strict";
// Settings > Voice: shortcuts (recorder), microphone, spoken replies,
// speech to text, on-device speech models. Uses state, call, invoke, listen,
// $, render and showError from settings.js.
const LANG_NAMES = { en: "English", es: "Spanish", fr: "French", de: "German", pt: "Portuguese (Brazil)", ar: "Arabic", hi: "Hindi", zh: "Chinese", ja: "Japanese", ko: "Korean", ru: "Russian" };
let recording = null;
let modelsShown = false;

async function renderVoice() {
  if (!state) return;
  const s = state.settings;
  $("voice-on").checked = s.voice_on;
  $("rate").value = s.speech_rate;
  $("voice-local").checked = s.voice_local;
  const lang = $("language");
  if (!lang.options.length) {
    lang.add(new Option("Detect automatically", ""));
    for (const c of Object.keys(LANG_NAMES)) lang.add(new Option(LANG_NAMES[c], c));
  }
  lang.value = s.voice_language;
  if (recording) return;
  try {
    const v = await invoke("voice_state");
    $("talk-keys").textContent = v.talk_display;
    $("open-keys").textContent = v.open_display;
    const mic = $("mic");
    mic.replaceChildren(new Option("Windows default", ""));
    for (const [i, m] of v.mics.entries()) mic.add(new Option(i === 0 ? `${m} (current default)` : m, m));
    mic.value = s.mic_device;
  } catch (e) {
    showError(String(e));
  }
}

async function renderModels() {
  const box = $("models");
  box.textContent = "Checking…";
  try {
    const r = await invoke("speech_models");
    $("models-note").textContent =
      r.note || "Speech to text on this PC: no key, no network. Download one, then Use it for push to talk.";
    box.replaceChildren(
      ...r.models.map(([id, ready]) => {
        const row = document.createElement("div");
        row.className = "model";
        const name = document.createElement("span");
        name.textContent = `${id}${state.settings.speech_model === id ? " (in use)" : ""}${ready ? "" : " · not downloaded"}`;
        row.append(name);
        const btn = (label, fn, primary) => {
          const b = document.createElement("button");
          b.type = "button";
          b.textContent = label;
          if (primary) b.className = "primary";
          b.disabled = r.runtime !== "ok";
          b.addEventListener("click", fn);
          row.append(b);
          return b;
        };
        if (ready) {
          if (state.settings.speech_model === id) btn("Stop using", () => saveVoice({ speech_model: "" }));
          else btn("Use", () => saveVoice({ speech_model: id }), true);
          btn("Remove", async () => {
            await call("remove_speech_model", { model: id });
            if (state.settings.speech_model === id) await saveVoice({ speech_model: "" });
            renderModels();
          });
        } else {
          const b = btn("Download", async () => {
            b.disabled = true;
            b.textContent = "Starting…";
            await call("install_speech_model", { model: id });
          });
          b.dataset.model = id;
        }
        return row;
      }),
    );
  } catch (e) {
    box.textContent = String(e);
  }
}

async function saveVoice(patch) {
  state.settings = await call("save_settings", { settings: { ...state.settings, ...patch } });
  render();
  renderVoice();
  if ("speech_model" in patch) renderModels();
}

window.afterRefresh = () => {
  renderVoice();
  if (!modelsShown) {
    modelsShown = true;
    renderModels();
  }
};

$("voice-on").addEventListener("change", (e) => saveVoice({ voice_on: e.target.checked }));
$("rate").addEventListener("change", (e) => saveVoice({ speech_rate: Number(e.target.value) }));
$("voice-local").addEventListener("change", (e) => saveVoice({ voice_local: e.target.checked }));
$("language").addEventListener("change", (e) => saveVoice({ voice_language: e.target.value }));
$("mic").addEventListener("change", (e) => saveVoice({ mic_device: e.target.value }));
$("test-voice").addEventListener("click", () => call("test_voice"));

function endRecording() {
  recording = null;
  document.querySelectorAll("kbd.recording").forEach((k) => k.classList.remove("recording"));
}

for (const b of document.querySelectorAll("button[data-record]")) {
  b.addEventListener("click", () => {
    recording = b.dataset.record;
    const k = $(recording === "talk" ? "talk-keys" : "open-keys");
    k.textContent = "Press the keys…";
    k.classList.add("recording");
    $("record-note").textContent = "Press the new shortcut, with Ctrl or Alt. Esc cancels.";
  });
}

document.addEventListener("keydown", async (ev) => {
  if (!recording) return;
  ev.preventDefault();
  const kind = recording;
  if (ev.key === "Escape") {
    endRecording();
    $("record-note").textContent = "";
    renderVoice();
    return;
  }
  if (["Control", "Alt", "Shift", "Meta"].includes(ev.key)) return;
  const key = ev.code === "Space" ? "space" : ev.code.replace(/^Key/, "").replace(/^Digit/, "").toLowerCase();
  const accel = [ev.ctrlKey && "ctrl", ev.altKey && "alt", ev.shiftKey && "shift", ev.metaKey && "super", key]
    .filter(Boolean)
    .join("+");
  endRecording();
  try {
    const shown = await invoke("set_shortcut", { kind, accel });
    $("record-note").textContent = `Saved: ${shown}`;
    state = await invoke("get_state");
  } catch (e) {
    $("record-note").textContent = String(e);
  }
  renderVoice();
});

listen("speech-model", ({ payload: p }) => {
  const b = document.querySelector(`button[data-model="${p.model}"]`);
  if (p.line.startsWith("progress ")) {
    if (b) b.textContent = `${Math.round(Number(p.line.slice(9)) * 100)}%`;
  } else if (p.line === "ready" || p.line === "done") {
    renderModels();
  } else if (p.line.startsWith("error")) {
    showError(`Download failed: ${p.line.slice(6)}`);
    renderModels();
  }
});
