//! The popover's session pipeline without the UI: connect to a brain, send one
//! request, print every UiEvent the popover would get. Dry run: nothing is
//! clicked or typed. Usage: session_demo [ws-url] [text]
fn main() {
    use freefall_app::session::{self, Mode, Opts, ToSession, UiEvent};
    let mut args = std::env::args().skip(1);
    let url = args.next().unwrap_or_else(|| "ws://127.0.0.1:8799/v1/session".into());
    let text = args.next().unwrap_or_else(|| "search for Jev".into());
    let (tx, rx) = std::sync::mpsc::channel();
    let h = session::spawn(
        {
            let guide = std::env::var("GLIDEWISE_DEMO_GUIDE").is_ok();
            Opts { brain_url: url, mode: if guide { Mode::Guide } else { Mode::DryRun }, drive_consent: false, private: None, countdown: 3, draw: guide }
        },
        move |e| {
            let _ = tx.send(e);
        },
    );
    h.send(ToSession::Text(text));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    while std::time::Instant::now() < deadline {
        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(e) => {
                println!("{}", serde_json::to_string(&e).unwrap());
                if matches!(&e, UiEvent::Task { state, .. } if state == "done") || matches!(e, UiEvent::Ended { .. }) {
                    break;
                }
            }
            Err(_) => continue,
        }
    }
    h.send(ToSession::Stop);
    std::thread::sleep(std::time::Duration::from_millis(300));
    for e in rx.try_iter() {
        println!("{}", serde_json::to_string(&e).unwrap());
    }
}
