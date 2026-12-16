//! The app's session with the brain: one thread that owns the Windows
//! backends (capture, UI Automation, input, the low-level hooks) and the
//! WebSocket. The popover sends it requests over a channel; it streams what
//! happens back as [`UiEvent`]s.
//!
//! Same rules as the macOS app: Esc twice and the Stop button stop
//! everything; touching the mouse or keyboard takes over in Drive mode;
//! confirmations wait for the user and a timeout means no.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde::Serialize;

pub use freefall_client_core::protocol::Mode;

/// What the popover asks the session to do.
#[derive(Debug, Clone)]
pub enum ToSession {
    Text(String),
    Stop,
    Confirm { id: String, approved: bool },
    /// The pointer is on the confirmation pill (hold) or left it.
    HoldConfirm { id: String, hold: bool },
    Insert(String),
    /// One push-to-talk chunk (24 kHz mono PCM16).
    Audio(Vec<u8>),
    /// The talk key went up: transcribe; `pointer` is where a spoken "click" lands.
    AudioEnd(Option<(f64, f64)>),
    /// The user cleared the drawings (one Esc): the brain is told.
    DrawingsCleared,
    /// History's Replay: started as a model task, never remembered.
    Replay(String),
    /// The planner's memory context ("" clears it).
    Memory(String),
    /// Live on (the app then streams the microphone as Audio) or off.
    LiveStart { provider: Option<String>, speak: bool },
    LiveStop,
    Shutdown,
}

/// What the popover shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiEvent {
    Connecting,
    Connected { session: String, brain: String, provider: Option<String>, mode: String, scope: String },
    Label { label: String, detail: Option<String> },
    Task { id: String, state: String, title: String, origin: Option<String>, notes: Vec<String> },
    Say { text: String },
    /// One command finished; `line` is what it was (`click 120 40`, `type "hi"`).
    Result { cmd_id: String, line: String, ok: bool, error: Option<String>, via: String },
    /// A line's six clocks in ms (History).
    Clock { cmd_id: String, obs: Option<f64>, net: Option<f64>, inf: Option<f64>, disp: Option<f64>, app: Option<f64>, fb: Option<f64> },
    LiveState { on: bool, provider: Option<String>, error: Option<String> },
    Transcript { role: String, text: String, last: bool },
    Activity { who: String, active: bool },
    /// The Live model's voice (PCM16 24 kHz); played by the app, not shown.
    #[serde(skip)]
    Voice(Vec<u8>),
    Confirm { id: String, summary: String, countdown: f64 },
    ConfirmDone { id: String, approved: bool, timed_out: bool },
    /// Held while the pointer is on the pill; `countdown` is what is left after.
    ConfirmHold { id: String, held: bool, countdown: f64 },
    Note { text: String },
    Stopped { why: String },
    Ended { reason: String },
    /// A draw line for the overlay, with its frame-to-screen mapping.
    Draw { cmd_id: String, line: String, region: [f64; 4], frame: [u32; 2], element: Option<[f64; 4]> },
    /// The gate is checking a line that acts at (x, y) global pixels; or it was withdrawn.
    Preview { cmd_id: String, x: f64, y: f64, withdrawn: bool },
    /// The user pressed Esc once.
    Escape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opts {
    pub brain_url: String,
    pub mode: Mode,
    pub drive_consent: bool,
    /// Private mode: the executable name (e.g. `notepad`). None: full screen.
    pub private: Option<String>,
    /// Settings' countdown cap in seconds (1..=10).
    pub countdown: u8,
    /// The overlay draws: advertise `draw` and send draw lines to it.
    pub draw: bool,
}

/// The pill waits the shorter of the brain's countdown and Settings; a
/// missing or nonsense value falls back to the cap (as on macOS).
pub fn confirm_wait(requested: f64, limit: f64) -> f64 {
    let cap = if limit.is_finite() && limit > 0.0 { limit } else { 10.0 };
    let asked = if requested.is_finite() && requested > 0.0 { requested } else { cap };
    asked.min(cap)
}

/// A confirmation's new deadline when the pointer goes onto the pill (`hold`)
/// or leaves it, and the seconds the pill then shows. Held: until the brain's
/// own limit (less a second, so the answer reaches it in time). Released: the
/// short wait starts again, never past that limit.
pub fn hold_deadline(asked_at: Instant, wait: f64, limit: f64, hold: bool, now: Instant) -> (Instant, f64) {
    let end = asked_at + Duration::from_secs_f64((limit - 1.0).max(wait));
    let until = if hold { end } else { (now + Duration::from_secs_f64(wait)).min(end) };
    (until, until.saturating_duration_since(now).as_secs_f64())
}

/// A running session thread.
pub struct Handle {
    pub opts: Opts,
    tx: Sender<ToSession>,
    alive: Arc<AtomicBool>,
}

impl Handle {
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn send(&self, m: ToSession) -> bool {
        self.alive() && self.tx.send(m).is_ok()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.tx.send(ToSession::Shutdown);
    }
}

pub fn spawn(opts: Opts, emit: impl Fn(UiEvent) + Send + 'static) -> Handle {
    let (tx, rx) = channel();
    let alive = Arc::new(AtomicBool::new(true));
    let flag = alive.clone();
    let o = opts.clone();
    std::thread::Builder::new()
        .name("freefall-session".into())
        .spawn(move || {
            emit(UiEvent::Connecting);
            let reason = match run(&o, &rx, &emit) {
                Ok(()) => "closed".to_string(),
                Err(e) => e,
            };
            flag.store(false, Ordering::SeqCst);
            emit(UiEvent::Ended { reason });
        })
        .expect("session thread");
    Handle { opts, tx, alive }
}

#[cfg(not(windows))]
fn run(_: &Opts, _: &Receiver<ToSession>, _: &dyn Fn(UiEvent)) -> Result<(), String> {
    Err("the session runs on Windows only".into())
}

#[cfg(windows)]
fn run(o: &Opts, rx: &Receiver<ToSession>, emit: &dyn Fn(UiEvent)) -> Result<(), String> {
    use freefall_client_core::privacy::{CaptureScope, private_display};
    use freefall_client_core::protocol::BrainEvent;
    use freefall_client_core::safety::{ConfirmPolicy, Decision};
    use freefall_client_core::transport::WsTransport;
    use freefall_client_core::{Client, ClientConfig};
    use freefall_windows::{CLIENT_NAME, win};

    win::init()?;
    let target = o.private.as_deref().map(win::find_target).transpose()?;
    let backends = win::backends(target, o.mode == Mode::Background)?;
    let monitor = win::monitor::Monitor::start()?;
    let mut cfg = ClientConfig::new(CLIENT_NAME);
    cfg.mode = o.mode;
    cfg.drive_consent = o.drive_consent;
    cfg.confirm = ConfirmPolicy::Ask;
    cfg.draw = o.draw;
    let scope_name = match (&o.private, target) {
        (Some(name), Some(binding)) => {
            let display = match backends.capture.displays().as_slice() {
                [] => return Err("no display".into()),
                [only] => only.id,
                displays => private_display(binding, displays, &backends.capture.windows())
                    .ok_or_else(|| format!("no visible window of {name} on any display"))?,
            };
            cfg.scope = CaptureScope::Private { display, binding, name: name.clone() };
            format!("only {name}")
        }
        _ => "full screen".to_string(),
    };
    let t = WsTransport::connect(&o.brain_url, Duration::from_secs(5))?;
    let mut c = Client::new(cfg, t, backends);
    c.set_user_monitor(Box::new(move || monitor.drain()));
    let created = c.start(Duration::from_secs(5))?;
    emit(UiEvent::Connected {
        session: created.session.clone(),
        brain: created.brain,
        provider: created.provider,
        mode: o.mode.as_str().to_string(),
        scope: scope_name,
    });
    c.capture_once()?;

    let mut active = false;
    let mut last_frame = Instant::now();
    let (mut n_results, mut n_said, mut n_log) = (c.results.len(), c.said.len(), c.log.len());
    let mut deadlines: HashMap<String, Instant> = HashMap::new();
    // Per confirmation: when it was asked, its short wait, and the brain's own
    // limit (pointing at the pill holds it up to that limit, never beyond).
    let mut asked: HashMap<String, (Instant, f64, f64)> = HashMap::new();
    let mut was_stopped = false;
    let mut lines: HashMap<String, String> = HashMap::new();
    let mut last_state = Instant::now() - Duration::from_secs(1);
    let mut live = false;
    loop {
        // Requests from the popover first: a Stop must never wait behind a read.
        loop {
            match rx.try_recv() {
                Ok(ToSession::Text(text)) => {
                    follow_pointer(&mut c);
                    c.capture_once()?;
                    last_frame = Instant::now();
                    c.send_text(&text)?;
                    active = true;
                }
                Ok(ToSession::Audio(pcm)) => c.send_audio(&pcm)?,
                Ok(ToSession::AudioEnd(pointer)) => {
                    c.end_audio(pointer)?;
                    active = true;
                }
                Ok(ToSession::Insert(text)) => {
                    c.insert_answer(&text)?;
                    active = true;
                }
                Ok(ToSession::Stop) => c.user_stop()?,
                Ok(ToSession::Replay(text)) => {
                    follow_pointer(&mut c);
                    c.capture_once()?;
                    last_frame = Instant::now();
                    c.send_replay(&text)?;
                    active = true;
                }
                Ok(ToSession::Memory(text)) => c.set_memory(&text)?,
                Ok(ToSession::LiveStart { provider, speak }) => {
                    c.live_start(provider.as_deref(), speak)?;
                    live = true;
                }
                Ok(ToSession::LiveStop) => {
                    c.live_stop()?;
                    live = false;
                }
                Ok(ToSession::DrawingsCleared) => c.draw_event(
                    freefall_client_core::protocol::brain::DrawKind::Cleared,
                    Vec::new(),
                    freefall_client_core::protocol::brain::DrawBy::User,
                )?,
                Ok(ToSession::Confirm { id, approved }) => {
                    if deadlines.remove(&id).is_some() {
                        asked.remove(&id);
                        c.reply_confirm(&id, approved)?;
                        emit(UiEvent::ConfirmDone { id, approved, timed_out: false });
                    }
                }
                Ok(ToSession::HoldConfirm { id, hold }) => {
                    if let (Some(d), Some(&(at, wait, limit))) = (deadlines.get_mut(&id), asked.get(&id)) {
                        let (until, countdown) = hold_deadline(at, wait, limit, hold, Instant::now());
                        *d = until;
                        emit(UiEvent::ConfirmHold { id, held: hold, countdown });
                    }
                }
                Ok(ToSession::Shutdown) | Err(TryRecvError::Disconnected) => {
                    c.release_input();
                    return Ok(());
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        let decision = c.poll_user()?;
        for _ in 0..std::mem::take(&mut c.escapes) {
            emit(UiEvent::Escape);
        }
        if decision == Decision::Interrupt {
            emit(UiEvent::Note { text: "You took over: Glidewise let go.".into() });
        }
        let event = c.pump(Duration::from_millis(100))?;
        match event {
            Some(BrainEvent::Label(l)) => emit(UiEvent::Label { label: l.label, detail: l.detail }),
            Some(BrainEvent::TaskUpdated(t)) => {
                match t.state.as_str() {
                    "done" | "stopped" | "failed" | "dismissed" => active = false,
                    _ => active = true,
                }
                let id = match &t.task_id {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let notes = match &t.notes {
                    Some(serde_json::Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
                    Some(serde_json::Value::String(s)) => vec![s.clone()],
                    _ => Vec::new(),
                };
                emit(UiEvent::Task { id, state: t.state, title: t.title, origin: t.origin, notes });
            }
            Some(BrainEvent::Error(e)) => emit(UiEvent::Note { text: e.message }),
            Some(BrainEvent::Clock(k)) => {
                emit(UiEvent::Clock { cmd_id: k.cmd_id, obs: k.obs, net: k.net, inf: k.inf, disp: k.disp, app: k.app, fb: k.fb })
            }
            Some(BrainEvent::LiveState(s)) => {
                live = s.on;
                emit(UiEvent::LiveState { on: s.on, provider: s.provider, error: s.error })
            }
            Some(BrainEvent::LiveTranscript(t)) => emit(UiEvent::Transcript {
                role: serde_json::to_value(t.role).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                text: t.text,
                last: t.is_final.unwrap_or(false),
            }),
            Some(BrainEvent::LiveActivity(a)) => emit(UiEvent::Activity {
                who: serde_json::to_value(a.who).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                active: a.active,
            }),
            Some(BrainEvent::Commands(batch)) => {
                if lines.len() > 512 {
                    lines.clear();
                }
                lines.extend(batch.cmds.into_iter().map(|w| (w.cmd_id, w.line)));
            }
            _ => {}
        }
        for v in c.voice.drain(..) {
            emit(UiEvent::Voice(v));
        }
        for d in c.draws.drain(..) {
            emit(UiEvent::Draw { cmd_id: d.cmd_id, line: d.line, region: d.region, frame: d.frame, element: d.element });
        }
        for p in c.previews.drain(..) {
            emit(UiEvent::Preview { cmd_id: p.cmd_id, x: p.x, y: p.y, withdrawn: p.withdrawn });
        }
        for s in &c.said[n_said..] {
            emit(UiEvent::Say { text: s.clone() });
        }
        n_said = c.said.len();
        for r in &c.results[n_results..] {
            let line = lines.get(&r.cmd_id).cloned().unwrap_or_default();
            let via = r.observed.as_ref().and_then(|o| o.get("via")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            emit(UiEvent::Result { cmd_id: r.cmd_id.clone(), line, ok: r.ok, error: r.error.clone(), via });
        }
        n_results = c.results.len();
        for line in &c.log[n_log..] {
            if line.starts_with("no frame") || line.starts_with("capture stopped") {
                emit(UiEvent::Note { text: line.clone() });
            }
        }
        n_log = c.log.len();
        // New confirmations: shown with their countdown; a timeout means no.
        for r in &c.confirms {
            if !deadlines.contains_key(&r.confirm_id) {
                let wait = confirm_wait(r.countdown_s, o.countdown as f64);
                let limit = if r.countdown_s.is_finite() && r.countdown_s > 0.0 { r.countdown_s } else { wait };
                deadlines.insert(r.confirm_id.clone(), Instant::now() + Duration::from_secs_f64(wait));
                asked.insert(r.confirm_id.clone(), (Instant::now(), wait, limit));
                emit(UiEvent::Confirm { id: r.confirm_id.clone(), summary: r.summary.clone(), countdown: wait });
            }
        }
        let now = Instant::now();
        let expired: Vec<String> = deadlines.iter().filter(|(_, d)| **d <= now).map(|(id, _)| id.clone()).collect();
        for id in expired {
            deadlines.remove(&id);
            asked.remove(&id);
            c.reply_confirm(&id, false)?;
            emit(UiEvent::ConfirmDone { id, approved: false, timed_out: true });
        }
        // A stop (Esc twice or the button) declines whatever still waited.
        if c.stopped() && !was_stopped && live {
            // Esc twice ends Live too (as on macOS).
            c.live_stop()?;
            live = false;
            emit(UiEvent::LiveState { on: false, provider: None, error: None });
        }
        if c.stopped() && !was_stopped {
            for id in deadlines.drain().map(|(id, _)| id) {
                emit(UiEvent::ConfirmDone { id, approved: false, timed_out: false });
            }
            emit(UiEvent::Stopped { why: "Stopped. Nothing else runs until your next request.".into() });
            active = false;
        }
        was_stopped = c.stopped();
        // client.state (held keys, pointer, focused element) when it changed:
        // the brain's Space/Return check reads the focus.
        if last_state.elapsed() >= Duration::from_millis(500) {
            last_state = Instant::now();
            if let Some((x, y)) = cursor_pos() {
                c.publish_state(freefall_client_core::protocol::Point { x, y })?;
            }
        }
        if active && last_frame.elapsed() >= Duration::from_secs(1) {
            follow_pointer(&mut c);
            c.capture_once()?;
            last_frame = Instant::now();
        }
    }
}

/// Full screen captures the display the pointer is on (as on macOS);
/// Private mode stays on its app's display.
#[cfg(windows)]
fn follow_pointer<T: freefall_client_core::transport::Transport>(c: &mut freefall_client_core::Client<T>) {
    use freefall_client_core::privacy::CaptureScope;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    if !matches!(c.cfg.scope, CaptureScope::FullScreen { .. }) {
        return;
    }
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return;
    }
    if let Some(id) = display_at(&c.displays(), p.x as f64, p.y as f64) {
        c.cfg.scope = CaptureScope::FullScreen { display: id };
    }
}

#[cfg(windows)]
fn cursor_pos() -> Option<(f64, f64)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x as f64, p.y as f64))
}

/// The display containing (x, y), global pixels (Windows reports scale 1).
pub fn display_at(displays: &[freefall_client_core::protocol::DisplayInfo], x: f64, y: f64) -> Option<u32> {
    displays
        .iter()
        .find(|d| x >= d.origin[0] && y >= d.origin[1] && x < d.origin[0] + d.width_pt && y < d.origin[1] + d.height_pt)
        .map(|d| d.id)
}

/// Apps with a visible window, by executable name, for the Private-mode picker.
#[cfg(windows)]
pub fn running_apps() -> Vec<String> {
    use freefall_windows::win::probe;
    let me = std::process::id();
    let mut names: Vec<String> = probe::raw_windows()
        .iter()
        .filter(|w| w.on_screen() && !w.tool && w.pid != me)
        .filter_map(|w| probe::image_path(w.pid))
        .filter(|p| !freefall_windows::winlist::is_frame_host_image(p))
        .filter_map(|p| std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .filter(|n| !["explorer", "ShellExperienceHost", "SearchHost", "StartMenuExperienceHost", "TextInputHost"]
            .iter()
            .any(|x| x.eq_ignore_ascii_case(n)))
        .collect();
    names.sort_by_key(|n| n.to_ascii_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

#[cfg(not(windows))]
pub fn running_apps() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_picks_its_display() {
        use freefall_client_core::protocol::DisplayInfo;
        let d = |id, x| DisplayInfo { id, width_pt: 1920.0, height_pt: 1080.0, scale: 1.0, origin: [x, 0.0] };
        let ds = [d(1, 0.0), d(2, 1920.0)];
        assert_eq!(display_at(&ds, 100.0, 100.0), Some(1));
        assert_eq!(display_at(&ds, 2000.0, 100.0), Some(2));
        assert_eq!(display_at(&ds, 5000.0, 100.0), None);
    }

    #[test]
    fn the_wait_is_the_shorter_and_never_nonsense() {
        assert_eq!(confirm_wait(60.0, 3.0), 3.0);
        assert_eq!(confirm_wait(2.0, 3.0), 2.0);
        assert_eq!(confirm_wait(f64::NAN, 5.0), 5.0);
        assert_eq!(confirm_wait(-1.0, 0.0), 10.0);
    }

    #[test]
    fn pointing_at_the_pill_holds_it_up_to_the_brains_limit() {
        let t0 = Instant::now();
        let secs = |a: Instant, b: Instant| (a - b).as_secs_f64();
        // Held: until the brain's 60 s limit, less a second.
        let (until, left) = hold_deadline(t0, 3.0, 60.0, true, t0 + Duration::from_secs(2));
        assert!((secs(until, t0) - 59.0).abs() < 1e-6 && (left - 57.0).abs() < 1e-6);
        // Let go: the short wait starts again.
        let now = t0 + Duration::from_secs(20);
        let (until, left) = hold_deadline(t0, 3.0, 60.0, false, now);
        assert!((secs(until, now) - 3.0).abs() < 1e-6 && (left - 3.0).abs() < 1e-6);
        // ...but never past the limit.
        let now = t0 + Duration::from_millis(58_500);
        let (until, left) = hold_deadline(t0, 3.0, 60.0, false, now);
        assert!((secs(until, t0) - 59.0).abs() < 1e-6 && left < 0.6);
        // A brain limit shorter than the wait never cuts the wait.
        let (until, _) = hold_deadline(t0, 3.0, 2.0, true, t0);
        assert!((secs(until, t0) - 3.0).abs() < 1e-6);
    }

    #[test]
    fn events_serialize_for_the_popover() {
        let e = UiEvent::Confirm { id: "k".into(), summary: "press return (send)".into(), countdown: 3.0 };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["kind"], "confirm");
        assert_eq!(v["countdown"], 3.0);
    }
}
