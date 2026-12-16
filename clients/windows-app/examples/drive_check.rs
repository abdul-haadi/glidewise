//! Drive mode end to end on this desktop: the Win32 fixture app, Private mode
//! bound to it, a scripted brain that clicks its field, types and presses its
//! button with real input (SendInput). The fixture reports what it got.
//! Usage: drive_check <fixture.exe> [ws-url]
use freefall_app::session::{self, Mode, Opts, ToSession, UiEvent};
use std::io::BufRead;
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let exe = args.next().expect("fixture exe");
    let url = args.next().unwrap_or_else(|| "ws://127.0.0.1:8799/v1/session".into());
    let mut fx = std::process::Command::new(exe).stdout(std::process::Stdio::piped()).spawn().expect("fixture");
    let (ltx, lrx) = std::sync::mpsc::channel();
    let out = fx.stdout.take().unwrap();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            let _ = ltx.send(l);
        }
    });
    println!("fixture: {}", lrx.recv_timeout(Duration::from_secs(10)).expect("fixture ready"));
    std::thread::sleep(Duration::from_millis(500));
    let (tx, rx) = std::sync::mpsc::channel();
    let h = session::spawn(
        Opts { brain_url: url, mode: Mode::Drive, drive_consent: true, private: Some("freefall-fixture".into()), countdown: 5, draw: false },
        move |e| {
            let _ = tx.send(e);
        },
    );
    h.send(ToSession::Text("type drive works and press the button".into()));
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(300)) {
            match &e {
                UiEvent::Confirm { id, summary, .. } => {
                    println!("confirm asked: {summary} -> allowing (test)");
                    h.send(ToSession::Confirm { id: id.clone(), approved: true });
                }
                _ => println!("{}", serde_json::to_string(&e).unwrap()),
            }
            if matches!(&e, UiEvent::Task { state, .. } if state == "done" || state == "stopped") || matches!(e, UiEvent::Ended { .. }) {
                break;
            }
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    for l in lrx.try_iter() {
        println!("fixture: {l}");
    }
    let _ = fx.kill();
}
