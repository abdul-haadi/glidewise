# Windows parity plan

Goal: a Windows app with every feature of the macOS app. Local branch `windows-parity`, not pushed.

## Where Windows stands today (v0.2.0)

`clients/windows` is a headless CLI (`freefall-windows`). It has the session, screen capture
(primary monitor), UI Automation, Dry-run / Background / Guide input, Private mode, Esc twice
and takeover, and keyboard layouts. Drive mode is refused. Nothing under `src/win/` or the MSI
has ever run on real Windows; it has only been type-checked.

Everything a user sees or sets up is missing: tray, popover, onboarding, settings, keys, voice
in and out, overlay and companion, confirmation pill, guide drawing, Live, history, memory,
app notes, updates, and brain launch and supervision.

## Architecture

- New crate `clients/windows-app`: a Tauri 2 app (Rust backend, HTML/CSS UI on WebView2).
  It links `freefall-windows` (the lib in `clients/windows`) and `clients/core`, so capture,
  UIA, input and the session runner are reused rather than rewritten.
- Windows: tray flyout (popover), command box, settings, history, onboarding. There is one
  transparent, click-through, topmost overlay webview per monitor for the companion, the
  confirmation pill and guide drawing. It is kept out of capture with
  `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
- Platform-neutral logic ported from Swift `GlidewiseCore` into `clients/core` (onboarding
  flow, disclosure, reconnect policy, shortcuts, memory, update check), so the Linux client can
  share it later.
- Storage: settings and history under `%APPDATA%\Glidewise`, logs under
  `%LOCALAPPDATA%\Glidewise`, API keys in Credential Manager (`CredWriteW`, target
  `ai.glidewise.app/<ENV>`).

## Milestones

| # | Milestone | Mac features covered | Main Windows APIs |
|---|---|---|---|
| M0 | Foundation check: build, unit tests, `e2e_windows` and a fixture session on this PC; fix what breaks | capture, UIA, background input, hooks | WGC, UIA, PostMessage, LL hooks |
| M1 | App shell: tray, single instance, brain launch and supervision, settings store, keys, open at login | tray icon/tooltip/menu, brain process, Keychain, launch at login | `Shell_NotifyIcon`, Job Object + stdin pipe, Credential Manager, `HKCU\...\Run` |
| M2 | Popover and command box: ask, status, steps with Stop, answer card Copy/Insert, mode switch, disclosure and consent, Private app picker | popover, command box, disclosure, Private picker | clipboard, `EnumWindows` |
| M3 | Onboarding: agent/model picker, key check, what is sent, permissions, practice dry run, Demo | onboarding, provider picker, key check, demo | `ms-settings:` links, `GraphicsCaptureAccess` |
| M4 | Voice: push to talk, shortcut recorder, mic streaming, STT settings, speech model install, spoken replies | push to talk, recorder, Audio, Speech, SpeechModel | LL keyboard hook, WASAPI (cpal), WinRT `SpeechSynthesis` |
| M5 | Overlay: companion buddy (states, flight, label, bubble), confirmation pill, guide drawing, capture of the pointer's monitor | Overlay, Buddy, Flight, ConfirmPill, DrawOverlay | layered webview, `SetWinEventHook`, `MonitorFromPoint` |
| M6 | Drive mode and missing commands: consent toggle, lift runner refusal, `client.state` focus, `open`, `copy` picture, element tables in full screen | Drive, Allow Drive, open/copy, AX for the frontmost app | `SendInput`, `ShellExecuteEx`, UIA `GetFocusedElement` |
| M7 | Live mode, History (six clocks, Replay), Memory, App notes | Live, History, Memory, App notes | WASAPI render |
| M8 | Updates and packaging: daily check, verify, install, roll back; app in the MSI with a Start-menu entry; brain fixes (`chatgpt.py` owner check, `_running_apps` on Windows) | Updates, ChatGPT plan via Codex | `msiexec`, `GetNamedSecurityInfoW` |

Each milestone ends with a run on this PC, not only type-checks.

## Progress

- **M0 done.** The client builds, 117 unit tests pass, and all 4 real-desktop e2e tests pass on Windows 10 22H2. Fixed: a
  second session on a new thread crashed in `WinCapture::new` (access violation). The MTA is now pinned with
  `CoIncrementMTAUsage` in `win::init`.
- **M1 done** (`clients/windows-app`). Tray, single instance, brain supervisor (Job Object + stdin pipe; verified the
  brain dies when the app is force-killed), settings JSON, Credential Manager keys (round-trip tested), Open at login,
  Settings window.
- **M2 done.** Popover (ask, status, steps with Stop, answer Copy/Insert, mode switch, consent, Private app picker,
  confirm card with countdown, where a timeout means no) and command box (Ctrl+Shift+Space). Core additions:
  `ConfirmPolicy::Ask`, `Client::user_stop`, `reply_confirm`, `insert_answer`, and `send_text` resumes after a stop.
  Verified headless with the Demo brain (`examples/session_demo.rs`).
- **M3 done.** Onboarding window on first launch (resumes where it left off), with tabs Agent, Windows checks and
  Voice, then Practice. The flow state machine is ported with its gates (consent; checks page always counted). Key
  check before saving (verified live: invalid keys are refused by OpenAI, Anthropic, Gemini and OpenRouter). Windows
  checks: a local capture test, the microphone privacy switches, and a note about admin windows. Practice: an instant
  "scroll down" (no key) or a dry-run plan on your screen. Settings has "Run setup again". The ChatGPT plan is hidden
  until M8. The Voice page sets speech-to-text and says push to talk comes in M4.
- **M4 done.** Push to talk: hold Ctrl+Space (Ctrl+Alt+Space with a CJK keyboard installed). It uses the
  global-shortcut plugin's press and release events, and the microphone is open only while the shortcut is held.
  Mic capture uses cpal/WASAPI, is resampled to 24 kHz mono PCM16 and sent in 40 ms chunks, then `input.audio.end`
  goes out with the pointer. A listening pill (shown without taking focus) shows the level, then the task's progress.
  Spoken replies use SAPI on this PC and are opt-in; the talk shortcut, Stop and Esc twice silence them. Settings >
  Voice has the shortcut recorder for both shortcuts, the mic choice, speed and Test, Whisper-local, language, and
  on-device speech models (download with progress, use, remove). Core: `send_audio`, `end_audio`. Verified: the real
  mic gives 40 ms chunks; a fixture recording went through the app's resampler, chunker and session into a brain with
  fake STT and started the spoken task; the SAPI voice spoke. Not done: the cloud (OpenAI) voice for replies, and a
  single Esc stopping speech (needs the M5 overlay hooks).
- **M5 done.** Overlay: one transparent, click-through, topmost window per monitor. It is excluded from capture
  (`WDA_EXCLUDEFROMCAPTURE`, set before the window is layered) and shown without taking focus; if it can't be
  excluded it stays off. The companion follows the pointer (60 Hz feed), takes on the session's state colors, flies to
  `computer.safety.started` targets and comes back on withdrawn, and shows the label and a speech bubble. The
  confirmation pill appears next to the target and takes no focus. The client advertises `draw`; the core turns draw
  lines into `Line::Draw` and queues them with their frame-to-screen mapping, `#N` uses the element's frame, and
  lines are refused over a password field (UIA `ElementFromPoint` + `IsPassword` at 9 points, never the value). The
  overlay JS parses the x-draw grammar and draws: box/highlight, circle, ellipse, line, arrow (curved or straight),
  stroke, step, label, card, text, pen and marker (animated), point, answer, erase @id or rect, clear. Options: @id,
  color, keep, width, speed, straight; limits are 24 drawings and 8 kept, fading after 6 s. One Esc clears the drawings
  (`draw.event` cleared) and silences speech; it is counted by the session's own hook monitor, because `Monitor` has a
  single process-wide sink and a second monitor would steal Esc twice from the session. Full screen captures the
  pointer's display. All Glidewise windows are kept out of capture. Tray item: "Show the overlay demo". Not done:
  clicking a drawing to dismiss it (the overlay is click-through), drawings following a moving window or element,
  SF Symbol icons, and overlays for monitors plugged in after launch.
- **M6 done.**
  - **Drive:** "Allow Drive mode" in Settings > Safety. Without it, Drive runs as Background, and the popover explains
    why the button is locked. Settings > Safety also has the countdown setting. Drive was verified end to end on this
    desktop: the fixture app in Private mode, a stand-in brain sending drive lines, then real SendInput clicks and
    typing; the fixture reported `pressed name=drive works`. The real brain never lets a scripted model drive (kept).
  - **`open`:** links (http, https, mailto, validated as on macOS), known folders, existing folder paths (never files or
    programs), and apps matched among the Start menu's apps via `shell:AppsFolder`. That covers desktop and Store apps;
    243 apps were found here.
  - **`copy X Y W H`:** the screen region goes to the clipboard as a CF_DIB picture. In Private mode the region must be
    inside the app's own windows.
  - **`client.state`:** published every 500 ms when it changes. It carries held keys, the pointer, the bound app when
    it is in front, and `ax_focus` (UIA focused element: role, name, dialog title; never a value; only the bound app
    when there is one).
  - **`ax.query` without a target:** answered for the app in front (its name is never sent).
  - **Core:** `Line::Copy`, and the `Input::open`, `Capture::copy_picture`, `Accessibility::focus` and
    `ProcessProbe::frontmost` seams, all with fake-backend tests.
  - **Live-checked without side effects:** the app list and name matching, the app in front, and the focused element.
    Not live-tested (to avoid changing your clipboard or opening apps): an actual `copy` and an actual app launch.
- **M7 done.**
  - **History:** a window from the tray or popover. Tasks are grouped by day with search. Each line shows its six
    clocks from `clock.report` (See/Send/Think/Act/App/Check), plus notes and what was said. Replay re-plans a task as
    a dry run and sends `input.text.append` with `replay:true`, so the brain never remembers it. Copy log and Clear are
    there too. Kept in `%APPDATA%\Glidewise\history.json`, newest 300.
  - **Memory:** a port of `MemoryStore` in `%USERPROFILE%\.glidewise\memory.json`. It keeps only user-started tasks,
    stated preferences, never secrets, and never the practice run or replays. `memory.set` goes out on connect and
    after each change. Settings > Privacy shows it and has a Forget button.
  - **Notes for one app:** Settings > Privacy, through the brain's `notes --json list/add/remove`. Apps are picked by
    executable name, which is the name used in Private mode.
  - **Live:** a switch in the popover. It asks for consent naming the Live model's company and is refused while voice
    stays on this PC. The microphone streams continuously; the agent's voice (media kind 3) plays through cpal and
    stops when you start talking; transcripts show in the popover. Esc twice ends Live. Choices are Gemini Live and
    OpenAI Realtime. Core: `send_replay`, `set_memory`, `live_start/stop`, voice frames, and `Clock`/`Live*` events;
    protocol `TaskUpdated` gains `notes` and `origin`. Verified with the brain's fake Live provider: Live on,
    voice-activity start/stop, and the utterance transcript. A real Live model needs a Gemini or OpenAI key.
- **M8 done: installer built, installed and tested on this PC.**
  - **Brain:**
    - `_win32.running_apps()` (app notes on Windows).
    - `_win32.trusted_path()`: owner and ACL check, verified with real ACLs. Everyone/Users write is refused; own
      files, Program Files and System32 are trusted. This re-enables the ChatGPT plan (Codex CLI: `codex.exe` or
      `codex.cmd` in npm, scoop or user folders).
    - `app_words.py`: the Windows app sets `GLIDEWISE_APP_PLATFORM=windows`, so messages say "Settings > API keys" and
      "this PC".
    - New `tests/test_win32_trust.py`; the old no-ownership test now models a platform without POSIX or Windows checks.
  - **App updates:** Settings > About has Check, Download and install, Check daily (opt-in), Roll back, and Release
    notes. The brain verifies the signed manifest and the SHA-256. The app checks the Authenticode publisher when the
    manifest names one, keeps each installer for rollback, then runs msiexec and restarts. Verified end to end with
    `tests/fake_github.py`: available, downloaded with progress, a wrong key refused, and no key in this build means
    `no_key`.
  - **MSI:** ships `bin\Glidewise.exe`. It adds a Start menu shortcut, a WebView2 launch condition and
    `AllowDowngrades` (rollback), and installs the brain with on-device speech (`[local-stt]`; `-NoLocalSpeech` to
    leave it out). Built: `out\Glidewise-0.2.0-x64.msi`, 94 MB.
  - **Fixes found by building:**
    - `RUSTFLAGS` broke on a checkout path with a space; now `CARGO_ENCODED_RUSTFLAGS`.
    - The tray app built in Tauri dev mode, which embedded the crate folder; now `custom-protocol`.
    - ureq's default TLS bundled aws-lc C code with the cargo home path; now Windows' SChannel and certificate store,
      with the key check re-verified live.
  - **Pre-existing on this PC:** `test_msi_paths` and `test_msi_rustflags` can't run here, because the PowerShell
    execution policy is unset and so blocks scripts. They fail the same way without these changes.
  - **Install test (installed MSI, driven through UI Automation):**
    - It installs to `C:\Program Files\Glidewise` and adds a Start menu entry.
    - It runs the bundled brain (`brain\python\python.exe`) on 127.0.0.1:8765.
    - Onboarding works through every step, and the practice dry run plans and touches nothing.
    - The popover runs tasks.
    - Screenshots can't see Glidewise's windows: they are excluded from capture by design, as on macOS. Test them
      through UI Automation instead (WebView2 exposes the page).
    - **Fixed:**
      - The popover's Settings and History buttons opened an empty window. A webview built inside a sync command
        handler deadlocks WebView2, and `run_on_main_thread` from the main thread runs inline, so `later()` in `lib.rs` queues it
        from a worker thread. Verified in the installed build: both open with content and close.
      - Onboarding said push to talk was "coming". It now shows the real talk shortcut.
      - A finished task showed the brain's idle "Listening" instead of Done.
      - A typed task appeared twice: once as the task and again in Recent as "sent".
      - Background mode with no app chosen now works as on the Mac. It used to refuse every line with
        `no_target_app`, so "open Notepad and type hello" by voice did nothing:
        - A click acts in the app under it (`Input::owner_at`).
        - `open "App"` makes the opened app the target (`Input::opened_app`, matched by image path:
          `open::image_matches`).
        - Keys go to whichever of those came last. A link or folder clears it.
        - Never Glidewise's own windows, and never an app that has exited.
        - Element lines still need a chosen app.
        - Tested by `background_without_a_chosen_app_acts_where_it_clicks_and_what_it_opens`, and live with
          `examples/bg_check.rs` (opened Notepad and typed into it in the background).
      - The confirmation pill seemed dead. Its buttons did work: a real click within the countdown answered, in
        both Background and Drive. But it declined after 3 s (the Mac default), before a user could find it and
        reach it.
        - Now resting the pointer on the pill (or the popover's card) holds the countdown, up to the brain's own
          60 s limit; leaving it restarts the short wait. See `hold_deadline` and `ToSession::HoldConfirm`.
        - The Windows default countdown is 10 s.
        - Verified live: the pointer held the pill past a 3 s countdown, and Allow then answered yes.
      - Background shortcuts (Ctrl+L, Win+E) stopped the task as `bad_command`. They are now
        `background_shortcut`, a refusal the brain recovers from (`RECOVERY_HINTS`): it clicks the control or
        uses `open` instead.
      - Misheard app names ("cloud" for Claude) now open the right app. `open::match_app` ends with a sound match,
        computed on this PC, so the app list never goes to the speech service:
        - Consonants as heard, vowels dropped, and the first letter must agree ("cloud", "clawed" and "Claude" are
          `KLT`).
        - Only when exactly one app sounds like that.
        - A phrase must match a whole app name.
        - Checked against this PC's 244 Start menu apps, plus a sweep of everyday words.
      - Every loose match (prefix, word or sound) now skips Start menu entries that uninstall, reset, repair or
        remove something; those open only by exact name. Before, "open files" picked "VLC media player - reset
        preferences and cache files".
      - Still open:
        - "crew" is too far from "Claude" to match.
        - An instant `open` that finds nothing stops instead of asking the model.
- Follow-up: the brain's notes say "Glidewise.app" and "Settings > Models" (Mac wording) on Windows too.

Run the app: `cd clients\windows-app; cargo build` and start `target\debug\Glidewise.exe`. It finds the brain in the repo's
`.venv`.

## Known Windows-specific traps

- Ctrl+Space is the IME toggle on CJK systems: check `ImmGetHotKey` in the shortcut recorder.
- `RegisterHotKey` has no key-up event, so push to talk must use the existing `WH_KEYBOARD_LL`
  hook in `hooks.rs`.
- Without `uiAccess=true` (which needs signing and an install under Program Files), hooks and
  input do not reach elevated windows. Say so in onboarding.
- Paths under `clients\target` add about 130 characters. Set `CARGO_TARGET_DIR` to a short path.
- Windows draws a yellow border while capturing unless
  `GraphicsCaptureAccess.RequestAccessAsync(Borderless)` is granted.
