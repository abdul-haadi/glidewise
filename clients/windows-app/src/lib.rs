//! Glidewise for Windows: the tray app. See WINDOWS-PARITY.md.
//!
//! M1: a tray icon with a status tooltip and menu, one instance per user, the
//! local brain started and supervised by the app, settings in `%APPDATA%`, API
//! keys in Credential Manager, and Open at login.
//! M2: the popover next to the tray (ask, status, steps with Stop, answer card
//! with Copy and Insert, mode switch, what is sent and consent, Private mode
//! app picker) and the floating command box (Ctrl+Shift+Space).
//! M3: first-run onboarding (agent and key check, what is sent, Windows
//! checks, voice settings, a practice dry run).
//! M4: push to talk (hold the talk shortcut; the microphone is open only while
//! it is held), a listening pill, spoken replies with the Windows voice, the
//! shortcut recorder, microphone choice and on-device speech models.
//! M5: the overlay: a companion that follows the pointer and flies to where it
//! is about to act, the confirmation pill next to it, and the model's
//! drawings (Guide); one Esc clears them. Glidewise's windows stay out of the
//! frames it sends.
//! M7: History (tasks by day, six clocks, Replay, Copy log), Memory, App
//! notes (through the brain's `notes` command) and Live mode.
//! M8: updates (check, verified download, Authenticode publisher, install,
//! roll back) and the brain's Windows wording.

pub mod audio;
pub mod brain;
pub mod creds;
pub mod disclosure;
pub mod history;
pub mod keycheck;
pub mod login;
pub mod memory;
pub mod onboarding;
pub mod permissions;
pub mod session;
pub mod settings;
pub mod shortcuts;
pub mod speech;
pub mod updates;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use settings::Settings;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Rect, RunEvent, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};


pub struct App {
    settings: Mutex<Settings>,
    supervisor: Mutex<brain::Supervisor>,
    status: Mutex<brain::Status>,
    /// Serializes brain checks so two settings changes never start two brains.
    busy: Mutex<()>,
    tray: Mutex<Option<TrayIcon>>,
    status_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    session: Mutex<Option<session::Handle>>,
    /// A confirmation is on screen: the popover stays open until it is answered.
    confirm_open: AtomicBool,
    /// The last label the brain showed ("Working", "Paused"...), for the tooltip.
    label: Mutex<String>,
    /// The first-run flow while onboarding is open.
    flow: Mutex<onboarding::Flow>,
    /// The last permissions checks all passed.
    perms_ok: AtomicBool,
    /// The practice run: one dry-run session whatever mode the user picked.
    forced_mode: Mutex<Option<session::Mode>>,
    speaker: speech::Speaker,
    /// The microphone while the talk shortcut is held.
    mic: Mutex<Option<audio::Mic>>,
    talking: AtomicBool,
    /// Where the pointer was when the talk shortcut went up.
    talk_pointer: Mutex<Option<(f64, f64)>>,
    /// The registered shortcuts: (talk, open).
    keys: Mutex<Option<(Shortcut, Shortcut)>>,
    /// Overlay window labels, one per monitor.
    overlays: Mutex<Vec<String>>,
    /// The model's drawings are on screen (one Esc clears them).
    drawings: AtomicBool,
    /// Where the last previewed line was about to act (the pill goes there).
    last_target: Mutex<Option<(f64, f64)>>,
    memory: Mutex<memory::Store>,
    history: Mutex<history::History>,
    /// The connected brain session's id (History's run keys).
    session_id: Mutex<String>,
    /// Live: the microphone streams continuously and the agent's voice plays.
    live_on: AtomicBool,
    live_mic: Mutex<Option<audio::Mic>>,
    player: Mutex<Option<audio::Player>>,
    /// The last update check's answer.
    update: Mutex<Option<updates::Answer>>,
}

fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Glidewise.exe"))
}

fn exe_dir() -> PathBuf {
    exe_path().parent().map(PathBuf::from).unwrap_or_default()
}

fn uv_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        out.push(home.join(".local").join("bin").join("uv.exe"));
        out.push(home.join(".cargo").join("bin").join("uv.exe"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        out.extend(std::env::split_paths(&path).map(|d| d.join("uv.exe")));
    }
    out
}

fn read_install() -> Option<brain::Install> {
    std::fs::read(settings::install_path()).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

/// The Python command for any `freefall.cli` call, the brain's own first.
pub fn python_command(args: Vec<String>) -> Result<brain::Command, &'static str> {
    let install = read_install();
    brain::python_command(args, install.as_ref(), &exe_dir(), &uv_candidates(), &|p| p.exists())
}

/// The keys handed to the brain this app starts (read from Credential Manager).
fn brain_keys(s: &Settings) -> BTreeMap<String, String> {
    brain::brain_key_accounts(&s.provider, &s.live_provider)
        .into_iter()
        .filter_map(|a| creds::read(a).map(|v| (a.to_string(), v)))
        .collect()
}

/// Who receives data with the current settings (Live is not on the Windows app yet).
fn recipients(s: &Settings) -> Vec<String> {
    disclosure::recipients(&s.provider, &s.model, None, creds::saved("OPENAI_API_KEY"))
}

/// Who receives data with Live on: the Live model's company too.
fn live_recipients(s: &Settings) -> Vec<String> {
    disclosure::recipients(&s.provider, &s.model, Some(&s.live_provider), creds::saved("OPENAI_API_KEY"))
}

/// The mode a session really gets: the Demo model only dry-runs (its script
/// would click blindly) or guides, and Drive needs consent (as on macOS).
fn effective_mode(s: &Settings) -> session::Mode {
    use session::Mode;
    let requested = match s.mode {
        settings::Mode::DryRun => Mode::DryRun,
        settings::Mode::Background => Mode::Background,
        settings::Mode::Drive => Mode::Drive,
        settings::Mode::Guide => Mode::Guide,
    };
    if brain::provider(&s.provider).scripted() {
        return if requested == Mode::Guide { Mode::Guide } else { Mode::DryRun };
    }
    if requested == Mode::Drive && !s.drive_consent {
        return Mode::Background;
    }
    requested
}

/// The providers the Windows app offers: all of them. The ChatGPT plan runs
/// the user's own Codex CLI, trusted on Windows by owner and ACL (M8).
pub fn providers() -> Vec<&'static brain::Provider> {
    brain::PROVIDERS.iter().collect()
}

fn session_opts(s: &Settings) -> session::Opts {
    session::Opts {
        brain_url: s.brain_url.clone(),
        mode: effective_mode(s),
        drive_consent: s.drive_consent,
        private: (!s.private_app.is_empty()).then(|| s.private_app.clone()),
        countdown: s.countdown,
        draw: true,
    }
}

fn status_line(status: &brain::Status, s: &Settings) -> String {
    let model = s.provider_spec();
    match status {
        brain::Status::Stopped => "Brain stopped".into(),
        brain::Status::Starting => "Starting the brain…".into(),
        brain::Status::Running => format!("Brain running ({model})"),
        brain::Status::External(_) => "Using a brain started outside the app".into(),
        brain::Status::Failed(_) => "Brain not running".into(),
    }
}

/// Tray tooltip: what Glidewise is doing and where the screen goes.
fn refresh_tooltip(app: &AppHandle) {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    let status = state.status.lock().unwrap().clone();
    let label = state.label.lock().unwrap().clone();
    let first = if label.is_empty() || !matches!(status, brain::Status::Running | brain::Status::External(_)) {
        status_line(&status, &s)
    } else {
        label
    };
    // Windows cuts tray tooltips at 127 characters.
    let tip: String = format!("Glidewise: {first}\n{}", disclosure::short(&recipients(&s))).chars().take(127).collect();
    if let Some(tray) = state.tray.lock().unwrap().as_ref() {
        let _ = tray.set_tooltip(Some(&tip));
    }
}

fn set_status(app: &AppHandle, status: brain::Status) {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    if let Some(item) = state.status_item.lock().unwrap().as_ref() {
        let _ = item.set_text(status_line(&status, &s));
    }
    *state.status.lock().unwrap() = status.clone();
    refresh_tooltip(app);
    let _ = app.emit("brain-status", &status);
}

/// Check the brain in the background: start it, restart it after a change,
/// or report the one someone else runs.
pub fn ensure_brain(app: &AppHandle, restart: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<App>();
        let _guard = state.busy.lock().unwrap();
        let s = state.settings.lock().unwrap().clone();
        set_status(&app, brain::Status::Starting);
        let want = brain::Want {
            brain_url: s.brain_url.clone(),
            provider_spec: s.provider_spec(),
            extra_arguments: s.serve_arguments(),
            auto_start: s.auto_start_brain,
        };
        let status = {
            let mut sup = state.supervisor.lock().unwrap();
            if restart {
                sup.stop();
            }
            let keys_settings = s.clone();
            match sup.ensure(&want, &move || brain_keys(&keys_settings), &python_command) {
                brain::Status::External(note) if note.is_empty() => {
                    let saved = brain::provider(&s.provider).key_account.is_some_and(creds::saved);
                    brain::Status::External(brain::external_note(&s.brain_url, &s.provider, saved))
                }
                other => other,
            }
        };
        set_status(&app, status);
    });
}

// MARK: - Settings window (M1)

#[derive(Serialize)]
struct StateView {
    settings: Settings,
    providers: Vec<&'static brain::Provider>,
    keys: BTreeMap<&'static str, bool>,
    status: brain::Status,
    status_line: String,
    open_at_login: bool,
    log_path: String,
    version: &'static str,
}

#[tauri::command]
fn get_state(app: AppHandle) -> StateView {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    let status = state.status.lock().unwrap().clone();
    StateView {
        status_line: status_line(&status, &s),
        settings: s,
        providers: providers(),
        keys: brain::key_accounts().into_iter().map(|a| (a, creds::saved(a))).collect(),
        status,
        open_at_login: login::enabled(&exe_path()),
        log_path: settings::brain_log_path().display().to_string(),
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// Save, tell every window, and restart what the change touches: the brain
/// (model, keys, voice flags) or the session (mode, Private mode, URL).
fn apply_settings(app: &AppHandle, new: Settings) -> Result<Settings, String> {
    let state = app.state::<App>();
    let new = new.sanitized();
    let old = state.settings.lock().unwrap().clone();
    new.save(&settings::settings_path()).map_err(|e| format!("Could not save settings: {e}"))?;
    *state.settings.lock().unwrap() = new.clone();
    let brain_changed = old.brain_url != new.brain_url
        || old.auto_start_brain != new.auto_start_brain
        || old.provider_spec() != new.provider_spec()
        || old.live_provider != new.live_provider
        || old.serve_arguments() != new.serve_arguments();
    if brain_changed {
        ensure_brain(app, false);
    }
    if old.speech_rate != new.speech_rate {
        state.speaker.set_rate(new.speech_rate);
    }
    if !new.voice_on {
        state.speaker.stop();
    }
    if talk_accel(&old) != talk_accel(&new) || old.open_shortcut != new.open_shortcut {
        register_shortcuts(app, &new);
    }
    if session_opts(&old) != session_opts(&new) || brain_changed {
        // The next request opens a session with the new settings.
        state.session.lock().unwrap().take();
    }
    refresh_tooltip(app);
    let _ = app.emit("settings-changed", &new);
    Ok(new)
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<Settings, String> {
    apply_settings(&app, settings)
}

#[tauri::command]
fn set_key(app: AppHandle, account: String, value: String) -> Result<bool, String> {
    creds::write(&account, &value)?;
    ensure_brain(&app, false);
    let _ = app.emit("settings-changed", &*app.state::<App>().settings.lock().unwrap());
    Ok(creds::saved(&account))
}

#[tauri::command]
fn delete_key(app: AppHandle, account: String) -> Result<(), String> {
    creds::delete(&account)?;
    ensure_brain(&app, false);
    let _ = app.emit("settings-changed", &*app.state::<App>().settings.lock().unwrap());
    Ok(())
}

#[tauri::command]
fn restart_brain(app: AppHandle) {
    ensure_brain(&app, true);
}

#[tauri::command]
fn set_open_at_login(on: bool) -> Result<bool, String> {
    login::set(&exe_path(), on)?;
    Ok(login::enabled(&exe_path()))
}

#[tauri::command]
fn open_log() -> Result<(), String> {
    let p = settings::brain_log_path();
    if !p.exists() {
        return Err("There is no brain log yet.".into());
    }
    std::process::Command::new("notepad.exe").arg(p).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// MARK: - Popover and command box (M2)

#[derive(Serialize)]
struct PopoverView {
    settings: Settings,
    effective_mode: &'static str,
    recipients: Vec<String>,
    disclosure: String,
    short: String,
    needs_consent: bool,
    unaccepted: Vec<String>,
    status: brain::Status,
    status_line: String,
    connected: bool,
    shortcut: String,
    talk: String,
    live_on: bool,
    live_name: String,
}

#[tauri::command]
fn popover_state(app: AppHandle) -> PopoverView {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    let status = state.status.lock().unwrap().clone();
    let r = recipients(&s);
    let settings_open = s.open_shortcut.clone();
    let talk = shortcuts::display(&talk_accel(&s));
    let live_name = settings::LIVE_CHOICES.iter().find(|(id, _)| *id == s.live_provider).map(|(_, n)| n.to_string()).unwrap_or_else(|| s.live_provider.clone());
    PopoverView {
        live_on: state.live_on.load(Ordering::SeqCst),
        live_name,
        talk,
        effective_mode: effective_mode(&s).as_str(),
        disclosure: disclosure::first_run(&r),
        short: disclosure::short(&r),
        needs_consent: !s.consent.covers(&r),
        unaccepted: s.consent.unaccepted(&r),
        status_line: status_line(&status, &s),
        connected: state.session.lock().unwrap().as_ref().is_some_and(|h| h.alive()),
        recipients: r,
        status,
        settings: s,
        shortcut: shortcuts::display(&settings_open),
    }
}

/// The running session, or a new one with the current settings. Nothing is
/// captured before the user accepted a disclosure that names every recipient.
fn with_session(app: &AppHandle, m: session::ToSession) -> Result<(), String> {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    if !s.consent.covers(&recipients(&s)) {
        show_popover(app, None);
        let _ = app.emit("needs-consent", ());
        return Err("Accept what Glidewise sends first.".into());
    }
    if let brain::Status::Failed(why) = &*state.status.lock().unwrap() {
        return Err(why.clone());
    }
    let mut opts = session_opts(&s);
    if let Some(m) = *state.forced_mode.lock().unwrap() {
        opts.mode = m;
    }
    let mut slot = state.session.lock().unwrap();
    let fresh = !slot.as_ref().is_some_and(|h| h.alive() && h.opts == opts);
    if fresh {
        let a = app.clone();
        *slot = Some(session::spawn(opts, move |e| on_session_event(&a, e)));
    }
    if slot.as_ref().is_some_and(|h| h.send(m)) { Ok(()) } else { Err("The session ended. Try again.".into()) }
}

fn on_session_event(app: &AppHandle, e: session::UiEvent) {
    use session::UiEvent;
    let state = app.state::<App>();
    if let UiEvent::Voice(pcm) = e {
        if let Some(p) = state.player.lock().unwrap().as_ref() {
            p.play(pcm);
        }
        return; // audio is played, never sent to the windows
    }
    record_history(app, &e);
    match &e {
        UiEvent::Say { text } if state.settings.lock().unwrap().voice_on => state.speaker.say(text),
        UiEvent::Stopped { .. } => state.speaker.stop(),
        UiEvent::Escape => on_escape(app),
        UiEvent::LiveState { on: false, .. } | UiEvent::Ended { .. } => live_cleanup(app),
        UiEvent::Activity { who, active: true } if who == "user" => {
            // The user talks over the model: its voice stops at once.
            if let Some(p) = state.player.lock().unwrap().as_ref() {
                p.flush();
            }
        }
        _ => {}
    }
    match &e {
        UiEvent::Confirm { .. } => {
            state.confirm_open.store(true, Ordering::SeqCst);
            if state.settings.lock().unwrap().show_buddy {
                show_pill(app);
            } else {
                show_popover(app, None);
            }
        }
        UiEvent::ConfirmDone { .. } | UiEvent::Stopped { .. } | UiEvent::Ended { .. } => {
            state.confirm_open.store(false, Ordering::SeqCst);
            hide_label(app, "pill");
        }
        UiEvent::Preview { x, y, withdrawn: false, .. } => *state.last_target.lock().unwrap() = Some((*x, *y)),
        UiEvent::Draw { line, .. } => {
            let clear = line.trim().eq_ignore_ascii_case("clear");
            state.drawings.store(!clear, Ordering::SeqCst);
        }
        _ => {}
    }
    // The practice run ends: the next session uses the mode the user picked.
    if let UiEvent::Task { state: st, .. } = &e
        && matches!(st.as_str(), "done" | "stopped" | "failed")
        && state.forced_mode.lock().unwrap().take().is_some()
    {
        state.session.lock().unwrap().take();
    }
    if let UiEvent::Ended { .. } = &e {
        state.forced_mode.lock().unwrap().take();
    }
    let label = match &e {
        UiEvent::Label { label, .. } => Some(label.clone()),
        UiEvent::Stopped { .. } => Some("Stopped".into()),
        UiEvent::Ended { .. } => Some(String::new()),
        UiEvent::Task { state, .. } if state == "done" => Some("Done".into()),
        _ => None,
    };
    if let Some(l) = label {
        *state.label.lock().unwrap() = l;
        refresh_tooltip(app);
    }
    let _ = app.emit("session", &e);
}

#[tauri::command]
fn send_text(app: AppHandle, text: String) -> Result<(), String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Type what you want Glidewise to do.".into());
    }
    with_session(&app, session::ToSession::Text(t.to_string()))
}

#[tauri::command]
fn stop_task(app: AppHandle) {
    app.state::<App>().speaker.stop();
    if let Some(h) = app.state::<App>().session.lock().unwrap().as_ref() {
        h.send(session::ToSession::Stop);
    }
}

#[tauri::command]
fn answer_confirm(app: AppHandle, id: String, approved: bool) {
    if let Some(h) = app.state::<App>().session.lock().unwrap().as_ref() {
        h.send(session::ToSession::Confirm { id, approved });
    }
}

/// The pointer went onto the confirmation (hold its countdown) or left it.
#[tauri::command]
fn hold_confirm(app: AppHandle, id: String, hold: bool) {
    if let Some(h) = app.state::<App>().session.lock().unwrap().as_ref() {
        h.send(session::ToSession::HoldConfirm { id, hold });
    }
}

/// Insert: close the popover so focus goes back to the app the user was in,
/// then the brain types the answer there (in the current mode).
#[tauri::command]
fn insert_answer(app: AppHandle, text: String) -> Result<(), String> {
    let line = disclosure::for_insert(&text).ok_or("Nothing to insert.")?;
    hide_popover(&app);
    let a = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        if let Err(e) = with_session(&a, session::ToSession::Insert(line)) {
            let _ = a.emit("session", session::UiEvent::Note { text: e });
        }
    });
    Ok(())
}

#[tauri::command]
fn accept_consent(app: AppHandle) -> Result<(), String> {
    let mut s = app.state::<App>().settings.lock().unwrap().clone();
    let r = recipients(&s);
    s.consent.accept(&r);
    apply_settings(&app, s).map(|_| ())
}

#[tauri::command]
fn list_apps() -> Vec<String> {
    session::running_apps()
}

#[tauri::command]
fn set_mode(app: AppHandle, mode: settings::Mode) -> Result<Settings, String> {
    let mut s = app.state::<App>().settings.lock().unwrap().clone();
    s.mode = mode;
    apply_settings(&app, s)
}

#[tauri::command]
fn set_private(app: AppHandle, name: String) -> Result<Settings, String> {
    let mut s = app.state::<App>().settings.lock().unwrap().clone();
    s.private_app = name;
    apply_settings(&app, s)
}

/// Run window work on the event loop after this command returns. Building a
/// webview inside a sync command handler deadlocks WebView2 on Windows: the
/// window appears with no page in it. Sync commands run on the main thread,
/// where `run_on_main_thread` runs at once, so queue it from another thread.
fn later(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let b = a.clone();
        let _ = a.run_on_main_thread(move || f(&b));
    });
}

#[tauri::command]
fn open_settings(app: AppHandle) {
    later(&app, |a| {
        hide_popover(a);
        show_settings(a);
    });
}

#[tauri::command]
fn hide_window(window: WebviewWindow) {
    let _ = window.hide();
}

// MARK: - Voice (M4)

/// The talk shortcut for these settings: the saved one, else the default
/// for this PC's keyboards.
fn talk_accel(s: &Settings) -> String {
    if s.talk_shortcut.is_empty() {
        shortcuts::default_talk(&shortcuts::installed_layout_languages()).to_string()
    } else {
        s.talk_shortcut.clone()
    }
}

/// (Re-)register both global shortcuts. A combo another app holds is
/// reported in the popover; the other one still works.
fn register_shortcuts(app: &AppHandle, s: &Settings) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let talk_s = talk_accel(s);
    let parse = |a: &str| a.parse::<Shortcut>().ok();
    let (Some(talk), Some(open)) = (parse(&talk_s), parse(&s.open_shortcut)) else { return };
    let mut problems = Vec::new();
    if gs.register(talk).is_err() {
        problems.push(format!("{} (push to talk) is used by another app. Pick another in Settings > Voice.", shortcuts::display(&talk_s)));
    }
    if gs.register(open).is_err() {
        problems.push(format!("{} (command box) is used by another app.", shortcuts::display(&s.open_shortcut)));
    }
    *app.state::<App>().keys.lock().unwrap() = Some((talk, open));
    for p in problems {
        let _ = app.emit("session", session::UiEvent::Note { text: p });
    }
}

fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, pressed: bool) {
    let keys = *app.state::<App>().keys.lock().unwrap();
    let Some((talk, open)) = keys else { return };
    if *shortcut == talk {
        if pressed { talk_start(app) } else { talk_end(app) }
    } else if *shortcut == open && pressed {
        toggle_command_box(app);
    }
}

#[derive(Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Talk {
    Listening { level: f32 },
    Transcribing,
    Error { message: String },
}

#[cfg(windows)]
fn cursor() -> Option<(f64, f64)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x as f64, p.y as f64))
}

#[cfg(not(windows))]
fn cursor() -> Option<(f64, f64)> {
    None
}

/// The talk shortcut went down: open the microphone and stream it.
fn talk_start(app: &AppHandle) {
    let state = app.state::<App>();
    if state.live_on.load(Ordering::SeqCst) {
        return; // Live already listens all the time
    }
    if state.talking.swap(true, Ordering::SeqCst) {
        return; // key repeat
    }
    state.speaker.stop(); // the talk shortcut silences a spoken reply
    let s = state.settings.lock().unwrap().clone();
    let refuse = |app: &AppHandle, why: String| {
        app.state::<App>().talking.store(false, Ordering::SeqCst);
        show_talk(app);
        let _ = app.emit("talk", Talk::Error { message: why });
    };
    if !s.onboarded {
        return refuse(app, "Finish setup first.".into());
    }
    if !s.consent.covers(&recipients(&s)) {
        show_popover(app, None);
        let _ = app.emit("needs-consent", ());
        state.talking.store(false, Ordering::SeqCst);
        return;
    }
    if let brain::Status::Failed(why) = &*state.status.lock().unwrap() {
        return refuse(app, why.clone());
    }
    show_talk(app);
    let _ = app.emit("talk", Talk::Listening { level: 0.0 });
    let (mic, rx) = audio::open((!s.mic_device.is_empty()).then(|| s.mic_device.clone()));
    *state.mic.lock().unwrap() = Some(mic);
    let a = app.clone();
    std::thread::spawn(move || {
        let (mut sent, mut failed) = (0usize, None::<String>);
        let mut last_level = std::time::Instant::now();
        for ev in rx {
            match ev {
                audio::MicEvent::Chunk(c) if failed.is_none() => match with_session(&a, session::ToSession::Audio(c)) {
                    Ok(()) => sent += 1,
                    Err(e) => failed = Some(e),
                },
                audio::MicEvent::Chunk(_) => {}
                audio::MicEvent::Level(l) => {
                    if last_level.elapsed() >= Duration::from_millis(60) {
                        last_level = std::time::Instant::now();
                        let _ = a.emit("talk", Talk::Listening { level: l });
                    }
                }
                audio::MicEvent::Error(e) => failed = failed.or(Some(e)),
                audio::MicEvent::Closed => break,
            }
        }
        let pointer = a.state::<App>().talk_pointer.lock().unwrap().take();
        if let Some(e) = failed {
            let _ = a.emit("talk", Talk::Error { message: e });
            return;
        }
        if sent == 0 {
            let _ = a.emit("talk", Talk::Error { message: "Hold the talk keys while you speak.".into() });
            return;
        }
        let _ = a.emit("talk", Talk::Transcribing);
        if let Err(e) = with_session(&a, session::ToSession::AudioEnd(pointer)) {
            let _ = a.emit("talk", Talk::Error { message: e });
        }
    });
}

/// The talk shortcut went up: close the microphone; the forwarder sends the
/// tail and asks the brain to transcribe.
fn talk_end(app: &AppHandle) {
    let state = app.state::<App>();
    if !state.talking.swap(false, Ordering::SeqCst) {
        return;
    }
    *state.talk_pointer.lock().unwrap() = cursor();
    if let Some(m) = state.mic.lock().unwrap().take() {
        m.stop();
    }
}

/// The listening pill: bottom center, above the taskbar, shown without
/// taking focus from the app the user is working in.
fn show_talk(app: &AppHandle) {
    let Some(w) = app.get_webview_window("talk") else { return };
    if let Ok(Some(m)) = app.primary_monitor() {
        let a = m.work_area();
        let size = w.outer_size().unwrap_or(PhysicalSize::new(320, 60));
        let x = a.position.x + (a.size.width as i32 - size.width as i32) / 2;
        let y = a.position.y + a.size.height as i32 - size.height as i32 - 24;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    show_no_activate(&w);
}

#[derive(Serialize)]
struct VoiceView {
    mics: Vec<String>,
    talk: String,
    talk_display: String,
    open_display: String,
}

#[tauri::command]
async fn voice_state(app: AppHandle) -> Result<VoiceView, String> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let mics = tauri::async_runtime::spawn_blocking(audio::input_devices).await.map_err(|e| e.to_string())?;
    let talk = talk_accel(&s);
    Ok(VoiceView { mics, talk_display: shortcuts::display(&talk), talk, open_display: shortcuts::display(&s.open_shortcut) })
}

/// Save a recorded shortcut. `kind`: "talk" or "open".
#[tauri::command]
fn set_shortcut(app: AppHandle, kind: String, accel: String) -> Result<String, String> {
    let a = shortcuts::normalize(&accel)?;
    let mut s = app.state::<App>().settings.lock().unwrap().clone();
    let other = if kind == "talk" { s.open_shortcut.clone() } else { talk_accel(&s) };
    if a == other {
        return Err("That shortcut is already used for the other action.".into());
    }
    a.parse::<Shortcut>().map_err(|_| "That shortcut cannot be registered.".to_string())?;
    match kind.as_str() {
        "talk" => s.talk_shortcut = a.clone(),
        "open" => s.open_shortcut = a.clone(),
        _ => return Err("unknown shortcut".into()),
    }
    apply_settings(&app, s)?;
    Ok(shortcuts::display(&a))
}

#[tauri::command]
fn test_voice(app: AppHandle) {
    let state = app.state::<App>();
    state.speaker.stop();
    state.speaker.say("This is how Glidewise sounds when it answers you.");
}

pub const SPEECH_MODELS: [&str; 4] = ["parakeet:v3", "canary:180m-flash", "whisper:small", "whisper:turbo"];

fn freefall_cli(args: &[&str]) -> Result<std::process::Command, String> {
    let mut a: Vec<String> = vec!["-m".into(), "freefall.cli".into()];
    a.extend(args.iter().map(|s| s.to_string()));
    let cmd = python_command(a)?;
    let mut c = std::process::Command::new(&cmd.executable);
    c.args(&cmd.arguments).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    Ok(c)
}

#[derive(Serialize)]
struct SpeechModels {
    /// "ok", "needs-runtime" or "unavailable".
    runtime: String,
    models: Vec<(String, bool)>,
    note: Option<String>,
}

#[tauri::command]
async fn speech_models() -> Result<SpeechModels, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let out = freefall_cli(&["speech-model", "status"])?.output().map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut runtime = "ok".to_string();
        let mut models = Vec::new();
        for line in text.lines() {
            match line.trim().split_once(' ') {
                Some((spec, st)) if SPEECH_MODELS.contains(&spec) => models.push((spec.to_string(), st == "ready")),
                _ if line.trim() == "needs-runtime" || line.trim() == "unavailable" => runtime = line.trim().into(),
                _ => {}
            }
        }
        let note = match runtime.as_str() {
            "needs-runtime" => Some(
                "On-device speech is not part of this brain yet. In the Glidewise folder run: .venv\\Scripts\\pip install -e .[local-stt]".into(),
            ),
            "unavailable" => Some("On-device speech needs Python 3.12 or 3.13 in the brain.".into()),
            _ => None,
        };
        Ok(SpeechModels { runtime, models, note })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Download a speech model; progress arrives as "speech-model" events.
#[tauri::command]
fn install_speech_model(app: AppHandle, model: String) -> Result<(), String> {
    if !SPEECH_MODELS.contains(&model.as_str()) {
        return Err("unknown model".into());
    }
    let mut c = freefall_cli(&["speech-model", "install", &model])?;
    let mut child = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take();
    std::thread::spawn(move || {
        use std::io::BufRead;
        if let Some(out) = stdout {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let _ = app.emit("speech-model", serde_json::json!({ "model": model, "line": line.trim() }));
            }
        }
        let ok = child.wait().is_ok_and(|s| s.success());
        let _ = app.emit("speech-model", serde_json::json!({ "model": model, "line": if ok { "done" } else { "error install failed" } }));
    });
    Ok(())
}

#[tauri::command]
async fn remove_speech_model(model: String) -> Result<(), String> {
    if !SPEECH_MODELS.contains(&model.as_str()) {
        return Err("unknown model".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let out = freefall_cli(&["speech-model", "remove", &model])?.output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stdout).trim().to_string()) }
    })
    .await
    .map_err(|e| e.to_string())?
}

// MARK: - Overlay (M5)

/// Keep a window out of every screen capture (Windows 10 2004 and later):
/// Glidewise's own windows never reach the model.
fn hide_from_capture(w: &WebviewWindow) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
        match w.hwnd() {
            Ok(h) => {
                let r = unsafe { SetWindowDisplayAffinity(HWND(h.0 as _), WDA_EXCLUDEFROMCAPTURE) };
                if let Err(e) = &r {
                    app_log(&format!("could not keep {} out of capture: {e}", w.label()));
                }
                r.is_ok()
            }
            Err(e) => {
                app_log(&format!("no window handle for {}: {e}", w.label()));
                false
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = w;
        false
    }
}

/// A line in `%LOCALAPPDATA%\Glidewise\Logs\app.log` (problems only; never keys or screen content).
pub fn app_log(msg: &str) {
    use std::io::Write;
    let p = settings::local_dir().join("Logs").join("app.log");
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{msg}");
    }
}

/// Show without activating: the user's app keeps the keyboard. Also keeps the
/// window from ever taking focus when clicked.
fn show_no_activate(w: &WebviewWindow) {
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        let hwnd = HWND(h.0 as _);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        return;
    }
    let _ = w.show();
}

fn hide_label(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.hide();
    }
}

/// One transparent, click-through, topmost overlay per monitor.
fn build_overlays(app: &AppHandle) -> tauri::Result<()> {
    let monitors = app.available_monitors()?;
    let mut labels = Vec::new();
    for (i, m) in monitors.iter().enumerate() {
        let label = format!("overlay-{i}");
        let w = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("overlay.html".into()))
            .title("Glidewise overlay")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .focused(false)
            .visible(false)
            .build()?;
        let _ = w.set_position(*m.position());
        let _ = w.set_size(*m.size());
        // Order matters. Out of capture first: the call can fail once the
        // window is layered (click-through makes it so). Then click-through,
        // which re-applies Tauri's own style flags (still "hidden"), and only
        // then show it without taking focus.
        if !hide_from_capture(&w) {
            // Never let the model see its own companion and drawings: no overlay then.
            app_log("the overlay could not be kept out of screen capture; it stays off");
            let _ = w.close();
            continue;
        }
        let _ = w.set_ignore_cursor_events(true);
        show_no_activate(&w);
        labels.push(label);
    }
    *app.state::<App>().overlays.lock().unwrap() = labels;
    Ok(())
}

#[derive(Serialize)]
struct OverlayGeometry {
    x: i32,
    y: i32,
    scale: f64,
    show_buddy: bool,
}

/// Where this overlay sits (physical pixels) and its scale, so it can place
/// global points; and whether the companion is on.
#[tauri::command]
fn overlay_geometry(app: AppHandle, window: WebviewWindow) -> OverlayGeometry {
    let p = window.outer_position().unwrap_or_default();
    OverlayGeometry {
        x: p.x,
        y: p.y,
        scale: window.scale_factor().unwrap_or(1.0),
        show_buddy: app.state::<App>().settings.lock().unwrap().show_buddy,
    }
}

/// The pointer, sent to the overlays at up to 60 Hz while it moves.
fn start_pointer_feed(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            std::thread::sleep(Duration::from_millis(16));
            let p = cursor();
            if p.is_none() || p == last {
                continue;
            }
            last = p;
            let (x, y) = p.unwrap();
            for label in app.state::<App>().overlays.lock().unwrap().iter() {
                let _ = app.emit_to(label.as_str(), "pointer", (x, y));
            }
        }
    });
}

/// One Esc from the user (seen by the session's own input monitor; one
/// process-wide hook only, so the session's Esc twice is never starved):
/// stop speaking and clear the drawings, and tell the brain.
fn on_escape(app: &AppHandle) {
    let state = app.state::<App>();
    state.speaker.stop();
    if state.drawings.swap(false, Ordering::SeqCst) {
        let _ = app.emit("clear-drawings", ());
        if let Some(h) = state.session.lock().unwrap().as_ref() {
            h.send(session::ToSession::DrawingsCleared);
        }
    }
}

/// The confirmation pill: next to where the line would act (or the pointer),
/// shown without taking focus; Allow and Cancel are clicks.
fn show_pill(app: &AppHandle) {
    let Some(w) = app.get_webview_window("pill") else { return };
    let at = app.state::<App>().last_target.lock().unwrap().take().or_else(cursor);
    if let Some((x, y)) = at {
        let size = w.outer_size().unwrap_or(PhysicalSize::new(360, 110));
        let (mut px, mut py) = (x as i32 + 24, y as i32 + 24);
        if let Ok(Some(m)) = app.monitor_from_point(x, y) {
            let a = m.work_area();
            px = px.min(a.position.x + a.size.width as i32 - size.width as i32 - 8).max(a.position.x + 8);
            py = py.min(a.position.y + a.size.height as i32 - size.height as i32 - 8).max(a.position.y + 8);
        }
        let _ = w.set_position(PhysicalPosition::new(px, py));
    }
    show_no_activate(&w);
}

/// A local, scripted look at the overlay (tray menu): the companion flies,
/// talks and draws on the primary monitor. No brain, no model, no input.
fn overlay_demo(app: &AppHandle) {
    use session::UiEvent::*;
    let app = app.clone();
    std::thread::spawn(move || {
        let Ok(Some(m)) = app.primary_monitor() else { return };
        let (p, z) = (m.position(), m.size());
        let region = [p.x as f64, p.y as f64, z.width as f64, z.height as f64];
        let frame = [z.width, z.height];
        let (w, h) = (z.width as f64, z.height as f64);
        let at = |fx: f64, fy: f64| (region[0] + w * fx, region[1] + h * fy);
        let emit = |e: session::UiEvent| on_session_event(&app, e);
        let draw = |line: String| on_session_event(&app, Draw { cmd_id: String::new(), line, region, frame, element: None });
        let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
        emit(Label { label: "Thinking".into(), detail: None });
        pause(900);
        emit(Say { text: "This is the overlay demo. Nothing is clicked.".into() });
        let (tx, ty) = at(0.5, 0.45);
        emit(Preview { cmd_id: "demo".into(), x: tx, y: ty, withdrawn: false });
        emit(Label { label: "Working".into(), detail: None });
        pause(1200);
        let (bx, by) = ((w * 0.3) as i64, (h * 0.3) as i64);
        draw(format!("box {bx} {by} {} {} \"A box with a label\" @demo-box", (w * 0.2) as i64, (h * 0.1) as i64));
        pause(500);
        draw(format!("arrow {} {} {} {} \"An arrow\"", (w * 0.6) as i64, (h * 0.6) as i64, bx + (w * 0.2) as i64, by + (h * 0.1) as i64));
        pause(500);
        draw(format!("step 1 {} {} \"Step one\" color=green", bx - 30, by + 20));
        pause(500);
        draw(format!("point {} {} \"Here\" color=orange", (w * 0.5) as i64, (h * 0.45) as i64));
        pause(500);
        draw(format!("card {} {} \"A card\\nfor tips and short answers.\"", (w * 0.65) as i64, (h * 0.25) as i64));
        pause(500);
        draw(format!("pen {} {} 60 -30 60 30 60 -30 60 30 color=pink", (w * 0.3) as i64, (h * 0.7) as i64));
        pause(2500);
        emit(Preview { cmd_id: "demo".into(), x: 0.0, y: 0.0, withdrawn: true });
        emit(Task { id: "demo".into(), state: "done".into(), title: "Overlay demo".into(), origin: None, notes: Vec::new() });
        emit(Say { text: "Press Esc once to clear the drawings.".into() });
    });
}

// MARK: - History, Memory, App notes, Live (M7)

/// History and Memory follow the session's events.
fn record_history(app: &AppHandle, e: &session::UiEvent) {
    use session::UiEvent;
    let state = app.state::<App>();
    let sid = state.session_id.lock().unwrap().clone();
    let path = settings::roaming_dir().join("history.json");
    match e {
        UiEvent::Connected { session, mode, .. } => {
            *state.session_id.lock().unwrap() = session.clone();
            let _ = mode;
            let s = state.settings.lock().unwrap().clone();
            if s.memory_on && state.forced_mode.lock().unwrap().is_none() {
                let ctx = state.memory.lock().unwrap().context();
                send_to_session(app, session::ToSession::Memory(ctx));
            }
        }
        UiEvent::Task { id, state: st, title, origin, notes } => {
            let mode = state.session.lock().unwrap().as_ref().map(|h| h.opts.mode.as_str()).unwrap_or("").to_string();
            let mut h = state.history.lock().unwrap();
            h.task(&sid, id, st, title, &mode, origin.as_deref(), notes.clone());
            let _ = h.save(&path);
            drop(h);
            // Memory keeps only tasks the user started, when they become active,
            // never the practice run or a replay.
            let s = state.settings.lock().unwrap().clone();
            if s.memory_on && st == "active" && origin.as_deref() == Some("user") && state.forced_mode.lock().unwrap().is_none() {
                let mut m = state.memory.lock().unwrap();
                m.record(title);
                let ctx = m.context();
                drop(m);
                send_to_session(app, session::ToSession::Memory(ctx));
            }
        }
        UiEvent::Result { cmd_id, line, ok, error, via } => {
            let mut h = state.history.lock().unwrap();
            h.result(&sid, cmd_id, line, *ok, via, error.clone());
            let _ = h.save(&path);
        }
        UiEvent::Clock { cmd_id, obs, net, inf, disp, app: a, fb } => {
            let mut h = state.history.lock().unwrap();
            h.clock(&sid, cmd_id, *obs, *net, *inf, *disp, *a, *fb);
            let _ = h.save(&path);
        }
        UiEvent::Say { text } => state.history.lock().unwrap().said(&sid, text),
        _ => {}
    }
}

/// Send to the running session only (never opens one).
fn send_to_session(app: &AppHandle, m: session::ToSession) {
    let app = app.clone();
    // From a session callback: never wait on the session lock in its own thread.
    std::thread::spawn(move || {
        if let Some(h) = app.state::<App>().session.lock().unwrap().as_ref() {
            h.send(m);
        }
    });
}

#[tauri::command]
fn history_list(app: AppHandle) -> Vec<history::Task> {
    app.state::<App>().history.lock().unwrap().tasks.clone()
}

#[tauri::command]
fn history_log(app: AppHandle, id: String) -> Option<String> {
    app.state::<App>().history.lock().unwrap().tasks.iter().find(|t| t.id == id).map(history::log_text)
}

#[tauri::command]
fn history_clear(app: AppHandle) -> Result<(), String> {
    let state = app.state::<App>();
    let mut h = state.history.lock().unwrap();
    h.clear();
    h.save(&settings::roaming_dir().join("history.json")).map_err(|e| e.to_string())
}

/// Replay a task as a dry run: Glidewise plans it again on the screen now and
/// posts nothing. The brain starts it as a model task (never remembered).
#[tauri::command]
fn history_replay(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<App>();
    let title = state.history.lock().unwrap().tasks.iter().find(|t| t.id == id).map(|t| t.title.clone()).ok_or("That task is gone.")?;
    *state.forced_mode.lock().unwrap() = Some(session::Mode::DryRun);
    state.session.lock().unwrap().take();
    with_session(&app, session::ToSession::Replay(title)).inspect_err(|_| {
        state.forced_mode.lock().unwrap().take();
    })
}

pub fn show_history(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("history") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if let Ok(w) = WebviewWindowBuilder::new(app, "history", WebviewUrl::App("history.html".into()))
        .title("Glidewise History")
        .inner_size(860.0, 560.0)
        .min_inner_size(640.0, 400.0)
        .center()
        .build()
    {
        hide_from_capture(&w);
    }
}

#[tauri::command]
fn open_history(app: AppHandle) {
    later(&app, |a| {
        hide_popover(a);
        show_history(a);
    });
}

#[derive(Serialize)]
struct MemoryView {
    on: bool,
    contents: memory::Contents,
    path: String,
}

#[tauri::command]
fn memory_get(app: AppHandle) -> MemoryView {
    let state = app.state::<App>();
    let m = state.memory.lock().unwrap();
    MemoryView { on: state.settings.lock().unwrap().memory_on, contents: m.contents.clone(), path: m.path.display().to_string() }
}

#[tauri::command]
fn memory_clear(app: AppHandle) -> Result<(), String> {
    app.state::<App>().memory.lock().unwrap().clear().map_err(|e| e.to_string())?;
    send_to_session(&app, session::ToSession::Memory(String::new()));
    Ok(())
}

/// The brain's `notes --json` answer (last JSON line of its output).
fn notes(args: &[&str]) -> Result<serde_json::Value, String> {
    let mut a = vec!["notes", "--json"];
    a.extend_from_slice(args);
    let out = freefall_cli(&a)?.output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let last = text.lines().rev().find(|l| l.trim_start().starts_with('{')).ok_or("The brain did not answer. Try again in a moment.")?;
    serde_json::from_str(last).map_err(|e| e.to_string())
}

#[tauri::command]
async fn notes_list() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(|| notes(&["list"])).await.map_err(|e| e.to_string())?
}

/// "--" ends the options: an app or note starting with "-" is still the app or note.
#[tauri::command]
async fn notes_add(app_name: String, note: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || notes(&["add", "--", &app_name, &note])).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn notes_remove(app_name: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || notes(&["remove", "--", &app_name])).await.map_err(|e| e.to_string())?
}

/// Live off: microphone closed, voice silent (from any path: the switch, Esc
/// twice, the brain turning it off, the session ending).
fn live_cleanup(app: &AppHandle) {
    let state = app.state::<App>();
    if !state.live_on.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some(m) = state.live_mic.lock().unwrap().take() {
        m.stop();
    }
    state.player.lock().unwrap().take();
    let _ = app.emit("live", false);
}

/// The Live switch. On: the Live model's company must be in what the user
/// accepted; then the microphone streams continuously and the model's voice
/// plays (only with Speak replies on).
#[tauri::command]
fn live_set(app: AppHandle, on: bool) -> Result<bool, String> {
    let state = app.state::<App>();
    if !on {
        if let Some(h) = state.session.lock().unwrap().as_ref() {
            h.send(session::ToSession::LiveStop);
        }
        live_cleanup(&app);
        return Ok(false);
    }
    if state.live_on.load(Ordering::SeqCst) {
        return Ok(true);
    }
    let s = state.settings.lock().unwrap().clone();
    if s.voice_local {
        return Err("Voice stays on this PC (Settings > Voice), so Live is off: it streams your voice to the Live model.".into());
    }
    if !s.consent.covers(&live_recipients(&s)) {
        let _ = app.emit("needs-consent", true);
        return Err(format!(
            "Live sends your voice and screen to {}. Accept that first.",
            disclosure::list(&s.consent.unaccepted(&live_recipients(&s)))
        ));
    }
    with_session(&app, session::ToSession::LiveStart { provider: Some(s.live_provider.clone()), speak: s.voice_on })?;
    state.live_on.store(true, Ordering::SeqCst);
    *state.player.lock().unwrap() = Some(audio::Player::start());
    let (mic, rx) = audio::open((!s.mic_device.is_empty()).then(|| s.mic_device.clone()));
    *state.live_mic.lock().unwrap() = Some(mic);
    let a = app.clone();
    std::thread::spawn(move || {
        for ev in rx {
            match ev {
                audio::MicEvent::Chunk(c) => {
                    if with_session(&a, session::ToSession::Audio(c)).is_err() {
                        break;
                    }
                }
                audio::MicEvent::Error(e) => {
                    let _ = a.emit("session", session::UiEvent::Note { text: e });
                    break;
                }
                audio::MicEvent::Level(_) => {}
                audio::MicEvent::Closed => break,
            }
        }
        live_cleanup(&a);
    });
    let _ = app.emit("live", true);
    Ok(true)
}

/// Accept the disclosure including the Live model's company.
#[tauri::command]
fn accept_live_consent(app: AppHandle) -> Result<(), String> {
    let mut s = app.state::<App>().settings.lock().unwrap().clone();
    let r = live_recipients(&s);
    s.consent.accept(&r);
    apply_settings(&app, s).map(|_| ())
}

// MARK: - Updates (M8)

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize)]
struct UpdateView {
    current: &'static str,
    daily: bool,
    answer: Option<updates::Answer>,
    rollback: Option<String>,
}

fn update_view(app: &AppHandle) -> UpdateView {
    let state = app.state::<App>();
    UpdateView {
        current: VERSION,
        daily: state.settings.lock().unwrap().update_daily,
        answer: state.update.lock().unwrap().clone(),
        rollback: updates::rollback_target(VERSION, &updates::kept_versions()),
    }
}

#[tauri::command]
fn update_state(app: AppHandle) -> UpdateView {
    update_view(&app)
}

fn run_update_check(app: &AppHandle) -> Result<updates::Answer, String> {
    let out = freefall_cli(&["update", "check", "--json", "--current", VERSION, "--platform", updates::PLATFORM])?
        .output()
        .map_err(|e| e.to_string())?;
    let a = updates::parse(&String::from_utf8_lossy(&out.stdout)).ok_or("The update check gave no answer.")?;
    *app.state::<App>().update.lock().unwrap() = Some(a.clone());
    Ok(a)
}

#[tauri::command]
async fn update_check(app: AppHandle) -> Result<UpdateView, String> {
    let a = app.clone();
    tauri::async_runtime::spawn_blocking(move || run_update_check(&a)).await.map_err(|e| e.to_string())??;
    Ok(update_view(&app))
}

/// Run an installer, then start Glidewise again: msiexec waits for this app to
/// quit (its files are replaced), then the new version starts.
fn install_and_restart(app: &AppHandle, msi: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let exe = exe_path();
        let line = format!(r#"/c msiexec /i "{}" /passive /norestart & start "" "{}""#, msi.display(), exe.display());
        std::process::Command::new("cmd.exe")
            .raw_arg(line)
            .creation_flags(0x0800_0000 | 0x0000_0008) // no window, detached
            .spawn()
            .map_err(|e| format!("Could not start the installer: {e}"))?;
    }
    quit(app);
    Ok(())
}

/// Download the verified installer, check its publisher, keep it, install it.
#[tauri::command]
async fn update_install(app: AppHandle) -> Result<(), String> {
    let a = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let answer = a.state::<App>().update.lock().unwrap().clone().ok_or("Check for updates first.")?;
        if answer.status != "available" {
            return Err("No update to install.".into());
        }
        let dir = updates::dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut child = freefall_cli(&[
            "update", "download", "--json", "--progress", "--current", VERSION, "--platform", updates::PLATFORM, "--to",
            &dir.display().to_string(),
        ])?
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
        let err = child.stderr.take();
        let ap = a.clone();
        let progress = std::thread::spawn(move || {
            use std::io::BufRead;
            if let Some(err) = err {
                for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        let _ = ap.emit("update-progress", v);
                    }
                }
            }
        });
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let _ = progress.join();
        let got = updates::parse(&String::from_utf8_lossy(&out.stdout)).ok_or("The download gave no answer.")?;
        if got.status != "downloaded" {
            return Err(got.error.or(got.message).unwrap_or_else(|| "The download failed.".into()));
        }
        let path = PathBuf::from(got.path.ok_or("The download gave no file.")?);
        let version = got.version.or(answer.version).ok_or("The download has no version.")?;
        if let Some(publisher) = answer.asset.as_ref().and_then(|x| x.publisher.clone()).filter(|p| !p.trim().is_empty()) {
            updates::signed_by(&path, &publisher)?;
        }
        // Kept under its version: the next update can roll back to it.
        let keep = dir.join(format!("Glidewise-{version}-x64.msi"));
        if path != keep {
            std::fs::rename(&path, &keep).or_else(|_| std::fs::copy(&path, &keep).map(|_| ())).map_err(|e| e.to_string())?;
        }
        install_and_restart(&a, &keep)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reinstall the newest kept installer older than this version.
#[tauri::command]
fn update_rollback(app: AppHandle) -> Result<(), String> {
    let v = updates::rollback_target(VERSION, &updates::kept_versions()).ok_or("No earlier version is kept on this PC.")?;
    let msi = updates::kept(&v).ok_or("That installer is gone.")?;
    install_and_restart(&app, &msi)
}

/// Open a GitHub page (release notes, releases) in the default browser.
#[tauri::command]
fn open_page(url: String) -> Result<(), String> {
    if !updates::safe_page(&url) {
        return Err("Only GitHub pages open from here.".into());
    }
    std::process::Command::new("explorer.exe").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The opt-in daily check: at most once a day, quietly; a newer version is
/// mentioned in the popover.
fn daily_update_check(app: &AppHandle) {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if !s.update_daily || now.saturating_sub(s.last_update_check) < 24 * 3600 {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20)); // after the brain is up
        let mut s = app.state::<App>().settings.lock().unwrap().clone();
        s.last_update_check = now;
        let _ = apply_settings(&app, s);
        if let Ok(a) = run_update_check(&app)
            && a.status == "available"
        {
            let v = a.version.unwrap_or_default();
            let _ = app.emit("session", session::UiEvent::Note { text: format!("Glidewise {v} is available: Settings > About.") });
        }
    });
}

// MARK: - Onboarding (M3)

fn facts(app: &AppHandle) -> onboarding::Facts {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    onboarding::Facts {
        consent_covered: s.consent.covers(&recipients(&s)),
        permissions_ok: state.perms_ok.load(Ordering::SeqCst),
    }
}

#[derive(Serialize)]
struct OnboardingView {
    step: onboarding::Step,
    position: String,
    can_back: bool,
    can_skip: bool,
    can_continue: bool,
    can_finish: bool,
    may_send: bool,
    settings: Settings,
    providers: Vec<&'static brain::Provider>,
    keys: BTreeMap<&'static str, bool>,
    key_missing: Option<String>,
    recipients: Vec<String>,
    disclosure: String,
    needs_consent: bool,
    unaccepted: Vec<String>,
    status: brain::Status,
    status_line: String,
    languages: [&'static str; 11],
}

/// The selected model needs a key that is not saved: what to tell the user.
fn key_missing(s: &Settings) -> Option<String> {
    let p = brain::provider(&s.provider);
    let account = p.key_account?;
    (!creds::saved(account)).then(|| format!("Paste your {} key first ({account}), or pick Demo.", p.name))
}

#[tauri::command]
fn onboarding_state(app: AppHandle) -> OnboardingView {
    let state = app.state::<App>();
    let f = facts(&app);
    let flow = state.flow.lock().unwrap().clone();
    let s = state.settings.lock().unwrap().clone();
    let status = state.status.lock().unwrap().clone();
    let r = recipients(&s);
    OnboardingView {
        step: flow.step,
        position: flow.position(),
        can_back: flow.can_go_back(),
        can_skip: flow.can_skip(),
        can_continue: flow.can_continue(f),
        can_finish: flow.can_finish(f),
        may_send: flow.may_send(f),
        providers: providers(),
        keys: brain::key_accounts().into_iter().map(|a| (a, creds::saved(a))).collect(),
        key_missing: key_missing(&s),
        disclosure: disclosure::first_run(&r),
        needs_consent: !s.consent.covers(&r),
        unaccepted: s.consent.unaccepted(&r),
        recipients: r,
        status_line: status_line(&status, &s),
        status,
        settings: s,
        languages: settings::LANGUAGES,
    }
}

/// next, back or skip. Finishing marks setup done and opens the popover.
#[tauri::command]
fn onboarding_move(app: AppHandle, action: String) -> Result<OnboardingView, String> {
    let state = app.state::<App>();
    let f = facts(&app);
    let (moved, finished, step) = {
        let mut flow = state.flow.lock().unwrap();
        let moved = match action.as_str() {
            "next" => flow.next(f),
            "back" => flow.back(),
            "skip" => flow.skip(f),
            _ => false,
        };
        (moved, flow.finished, flow.step)
    };
    if !moved {
        return Err(match (action.as_str(), step) {
            (_, onboarding::Step::Share) => "Accept what Glidewise sends first.".into(),
            _ => "Not yet.".into(),
        });
    }
    let mut s = state.settings.lock().unwrap().clone();
    if finished {
        s.onboarded = true;
        s.onboarding_step = None;
    } else {
        s.onboarding_step = Some(step);
    }
    apply_settings(&app, s)?;
    if finished {
        later(&app, |a| {
            if let Some(w) = a.get_webview_window("onboarding") {
                let _ = w.close();
            }
            show_popover(a, None);
        });
    }
    Ok(onboarding_state(app))
}

#[derive(Serialize)]
struct KeyResult {
    verdict: keycheck::Verdict,
    message: &'static str,
    saved: bool,
}

/// Check a pasted key with its company, then save it in Credential Manager.
/// `force`: save even when the check could not reach the company.
#[tauri::command]
async fn check_key(app: AppHandle, provider: String, key: String, force: bool) -> Result<KeyResult, String> {
    let p = brain::provider(&provider);
    let account = p.key_account.ok_or("This model needs no key.")?;
    let k = key.trim().to_string();
    if k.is_empty() {
        return Err("Paste a key first.".into());
    }
    let name = p.name.to_string();
    let verdict = tauri::async_runtime::spawn_blocking(move || keycheck::check(&name, &k))
        .await
        .map_err(|e| e.to_string())?;
    let save = verdict.saves() || (force && verdict == keycheck::Verdict::Unreachable);
    if save {
        creds::write(account, key.trim())?;
        ensure_brain(&app, false);
        let _ = app.emit("settings-changed", &*app.state::<App>().settings.lock().unwrap());
    }
    Ok(KeyResult {
        verdict,
        message: if save && verdict == keycheck::Verdict::Unreachable {
            "Saved in Credential Manager without a check."
        } else {
            verdict.message()
        },
        saved: save,
    })
}

#[tauri::command]
async fn permission_checks(app: AppHandle) -> Result<Vec<permissions::Check>, String> {
    let checks = tauri::async_runtime::spawn_blocking(permissions::checks).await.map_err(|e| e.to_string())?;
    app.state::<App>().perms_ok.store(checks.iter().all(|c| c.ok), Ordering::SeqCst);
    Ok(checks)
}

#[tauri::command]
fn open_privacy(uri: String) -> Result<(), String> {
    permissions::open_settings_page(&uri)
}

/// The practice page: a dry run on your own screen. `instant` sends "scroll
/// down", which the brain answers without any model or key.
#[tauri::command]
fn practice_run(app: AppHandle, instant: bool) -> Result<(), String> {
    let state = app.state::<App>();
    let s = state.settings.lock().unwrap().clone();
    if !state.flow.lock().unwrap().may_send(facts(&app)) {
        return Err("Accept what Glidewise sends first.".into());
    }
    if !instant && let Some(why) = key_missing(&s) {
        return Err(why);
    }
    *state.forced_mode.lock().unwrap() = Some(session::Mode::DryRun);
    state.session.lock().unwrap().take();
    let text = if instant {
        "scroll down"
    } else {
        "Find the most obvious button on screen and say what it does. Dry run: do not change anything."
    };
    with_session(&app, session::ToSession::Text(text.into())).inspect_err(|_| {
        state.forced_mode.lock().unwrap().take();
    })
}

pub fn show_onboarding(app: &AppHandle) {
    {
        let state = app.state::<App>();
        let saved = state.settings.lock().unwrap().onboarding_step;
        let f = facts(app);
        *state.flow.lock().unwrap() = onboarding::Flow::resume(saved, f);
    }
    if let Some(w) = app.get_webview_window("onboarding") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if let Ok(w) = WebviewWindowBuilder::new(app, "onboarding", WebviewUrl::App("onboarding.html".into()))
        .title("Welcome to Glidewise")
        .inner_size(760.0, 620.0)
        .min_inner_size(640.0, 540.0)
        .center()
        .build()
    {
        hide_from_capture(&w);
    }
}

#[tauri::command]
fn open_onboarding(app: AppHandle) {
    later(&app, |a| show_onboarding(a));
}

pub fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if let Ok(w) = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("Glidewise Settings")
        .inner_size(640.0, 720.0)
        .min_inner_size(520.0, 480.0)
        .center()
        .build()
    {
        hide_from_capture(&w);
    }
}

/// A borderless window that hides when it loses focus (unless a
/// confirmation is waiting in it).
fn flyout(app: &AppHandle, label: &str, url: &str, w: f64, h: f64) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
        .title("Glidewise")
        .inner_size(w, h)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(true)
        .visible(false)
        .build()?;
    hide_from_capture(&win);
    let handle = app.clone();
    let me = win.clone();
    win.on_window_event(move |e| {
        if let WindowEvent::Focused(false) = e
            && !handle.state::<App>().confirm_open.load(Ordering::SeqCst)
        {
            let _ = me.hide();
        }
    });
    Ok(win)
}

/// Show the popover next to the tray icon: above it with the taskbar at the
/// bottom, below it with the taskbar at the top, kept inside the work area.
fn show_popover(app: &AppHandle, anchor: Option<Rect>) {
    let Some(w) = app.get_webview_window("popover") else { return };
    // Opened from the menu or a second launch: bottom right, above the taskbar.
    let anchor = anchor.or_else(|| {
        let m = app.primary_monitor().ok().flatten()?;
        let a = m.work_area();
        let corner = PhysicalPosition::new(a.position.x + a.size.width as i32 - 40, a.position.y + a.size.height as i32);
        Some(Rect { position: corner.into(), size: PhysicalSize::new(1, 1).into() })
    });
    if let Some(rect) = anchor {
        let (pos, size) = (rect.position.to_physical::<f64>(1.0), rect.size.to_physical::<f64>(1.0));
        let PhysicalSize { width: pw, height: ph } = w.outer_size().unwrap_or(PhysicalSize::new(400, 640));
        let (pw, ph) = (pw as f64, ph as f64);
        let cx = pos.x + size.width / 2.0;
        let (mut x, mut y) = (cx - pw / 2.0, pos.y - ph - 8.0);
        if let Ok(Some(m)) = app.monitor_from_point(cx, pos.y) {
            let area = m.work_area();
            let (ax, ay) = (area.position.x as f64, area.position.y as f64);
            let (aw, ah) = (area.size.width as f64, area.size.height as f64);
            if y < ay {
                y = pos.y + size.height + 8.0; // taskbar at the top
            }
            x = x.clamp(ax + 8.0, (ax + aw - pw - 8.0).max(ax));
            y = y.clamp(ay + 8.0, (ay + ah - ph - 8.0).max(ay));
        }
        let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    }
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit("popover-shown", ());
}

fn hide_popover(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("popover") {
        let _ = w.hide();
    }
}

fn toggle_popover(app: &AppHandle, anchor: Rect) {
    match app.get_webview_window("popover") {
        Some(w) if w.is_visible().unwrap_or(false) => {
            let _ = w.hide();
        }
        _ => show_popover(app, Some(anchor)),
    }
}

/// The command box: centered in the upper third of the screen with the pointer.
fn toggle_command_box(app: &AppHandle) {
    let Some(w) = app.get_webview_window("command") else { return };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    if let Ok(Some(m)) = w.current_monitor() {
        let area = m.work_area();
        let size = w.outer_size().unwrap_or(PhysicalSize::new(600, 72));
        let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
        let y = area.position.y + area.size.height as i32 / 4;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit("command-shown", ());
}

fn quit(app: &AppHandle) {
    let state = app.state::<App>();
    state.session.lock().unwrap().take();
    state.supervisor.lock().unwrap().stop();
    app.exit(0);
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "Starting…", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Glidewise", true, None::<&str>)?;
    let command = MenuItem::with_id(app, "command", "Ask Glidewise…", true, None::<&str>)?;
    let restart = MenuItem::with_id(app, "restart", "Restart the brain", true, None::<&str>)?;
    let log = MenuItem::with_id(app, "log", "Show the brain log", true, None::<&str>)?;
    let demo = MenuItem::with_id(app, "overlay-demo", "Show the overlay demo", true, None::<&str>)?;
    let hist = MenuItem::with_id(app, "history", "History…", true, None::<&str>)?;
    let upd = MenuItem::with_id(app, "updates", "Check for updates…", true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Glidewise", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[&status, &sep()?, &open, &command, &hist, &settings_item, &sep()?, &demo, &upd, &restart, &log, &sep()?, &quit_item],
    )?;
    let tray = TrayIconBuilder::with_id("freefall")
        .icon(app.default_window_icon().cloned().expect("app icon"))
        .tooltip("Glidewise")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_popover(app, None),
            "command" => toggle_command_box(app),
            "settings" => show_settings(app),
            "restart" => ensure_brain(app, true),
            "overlay-demo" => overlay_demo(app),
            "history" => show_history(app),
            "updates" => {
                show_settings(app);
                let _ = app.emit("show-about", ());
            }
            "log" => {
                let _ = open_log();
            }
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = e {
                toggle_popover(tray.app_handle(), rect);
            }
        })
        .build(app)?;
    let state = app.state::<App>();
    *state.tray.lock().unwrap() = Some(tray);
    *state.status_item.lock().unwrap() = Some(status);
    Ok(())
}

pub fn run() {
    use tauri_plugin_global_shortcut::Builder as ShortcutBuilder;
    let background = std::env::args().any(|a| a == login::HIDDEN_FLAG);
    let app_state = App {
        settings: Mutex::new(Settings::load(&settings::settings_path())),
        supervisor: Mutex::new(brain::Supervisor::new(settings::brain_log_path())),
        status: Mutex::new(brain::Status::Stopped),
        busy: Mutex::new(()),
        tray: Mutex::new(None),
        status_item: Mutex::new(None),
        session: Mutex::new(None),
        confirm_open: AtomicBool::new(false),
        label: Mutex::new(String::new()),
        flow: Mutex::new(onboarding::Flow::default()),
        perms_ok: AtomicBool::new(false),
        forced_mode: Mutex::new(None),
        speaker: speech::Speaker::start(0.5),
        mic: Mutex::new(None),
        talking: AtomicBool::new(false),
        talk_pointer: Mutex::new(None),
        keys: Mutex::new(None),
        overlays: Mutex::new(Vec::new()),
        drawings: AtomicBool::new(false),
        last_target: Mutex::new(None),
        memory: Mutex::new(memory::Store::open(&memory::default_dir())),
        history: Mutex::new(history::History::load(&settings::roaming_dir().join("history.json"))),
        session_id: Mutex::new(String::new()),
        live_on: AtomicBool::new(false),
        live_mic: Mutex::new(None),
        player: Mutex::new(None),
        update: Mutex::new(None),
    };
    let shortcuts = ShortcutBuilder::new()
        .with_handler(|app, shortcut, event| on_shortcut(app, shortcut, event.state == ShortcutState::Pressed))
        .build();
    let app = tauri::Builder::default()
        // A second launch (Start menu, login, double-click) opens the running one.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if app.state::<App>().settings.lock().unwrap().onboarded {
                show_popover(app, None)
            } else {
                show_onboarding(app)
            }
        }))
        .plugin(shortcuts)
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_settings,
            set_key,
            delete_key,
            restart_brain,
            set_open_at_login,
            open_log,
            popover_state,
            send_text,
            stop_task,
            answer_confirm,
            hold_confirm,
            insert_answer,
            accept_consent,
            list_apps,
            set_mode,
            set_private,
            open_settings,
            hide_window,
            onboarding_state,
            onboarding_move,
            check_key,
            permission_checks,
            open_privacy,
            practice_run,
            open_onboarding,
            voice_state,
            set_shortcut,
            test_voice,
            speech_models,
            install_speech_model,
            remove_speech_model,
            overlay_geometry,
            history_list,
            history_log,
            history_clear,
            history_replay,
            open_history,
            memory_get,
            memory_clear,
            notes_list,
            notes_add,
            notes_remove,
            live_set,
            accept_live_consent,
            update_state,
            update_check,
            update_install,
            update_rollback,
            open_page
        ])
        .setup(move |app| {
            build_tray(app.handle())?;
            flyout(app.handle(), "popover", "popover.html", 380.0, 600.0)?;
            flyout(app.handle(), "command", "command.html", 600.0, 64.0)?;
            for (label, url, w, h) in [("talk", "talk.html", 320.0, 60.0), ("pill", "pill.html", 360.0, 110.0)] {
                let win = WebviewWindowBuilder::new(app.handle(), label, WebviewUrl::App(url.into()))
                    .title("Glidewise")
                    .inner_size(w, h)
                    .decorations(false)
                    .resizable(false)
                    .skip_taskbar(true)
                    .always_on_top(true)
                    .focused(false)
                    .shadow(true)
                    .visible(false)
                    .build()?;
                hide_from_capture(&win);
            }
            build_overlays(app.handle())?;
            start_pointer_feed(app.handle());
            {
                let s = app.state::<App>().settings.lock().unwrap().clone();
                app.state::<App>().speaker.set_rate(s.speech_rate);
                register_shortcuts(app.handle(), &s);
            }
            ensure_brain(app.handle(), false);
            daily_update_check(app.handle());
            let onboarded = app.state::<App>().settings.lock().unwrap().onboarded;
            if !onboarded {
                show_onboarding(app.handle());
            } else if !background {
                show_popover(app.handle(), None);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Glidewise failed to start");
    app.run(|app, event| match event {
        // Closing the last window keeps Glidewise in the tray; Quit exits.
        RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
        RunEvent::Exit => {
            let state = app.state::<App>();
            state.session.lock().unwrap().take();
            state.supervisor.lock().unwrap().stop();
        }
        _ => {}
    });
}
