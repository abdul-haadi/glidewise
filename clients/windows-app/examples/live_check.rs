//! Live mode through the app's session: live.start with the brain's scripted
//! Live provider (fake:fixture, dry run), then a speech recording and silence
//! streamed like the microphone. Prints what the popover would get.
//! Usage: live_check <wav> [ws-url]
use freefall_app::audio::{Chunker, Resampler, to_i16};
use freefall_app::session::{self, Mode, Opts, ToSession, UiEvent};
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let wav = std::fs::read(args.next().expect("wav")).unwrap();
    let url = args.next().unwrap_or_else(|| "ws://127.0.0.1:8799/v1/session".into());
    // 16-bit mono WAV, data chunk after the 44-byte header (the fixtures are plain PCM).
    let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
    let samples: Vec<f32> = wav[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
    let (tx, rx) = std::sync::mpsc::channel();
    let h = session::spawn(
        Opts { brain_url: url, mode: Mode::DryRun, drive_consent: false, private: None, countdown: 3, draw: false },
        move |e| {
            let _ = tx.send(e);
        },
    );
    h.send(ToSession::LiveStart { provider: Some("fake:fixture".into()), speak: true });
    std::thread::sleep(Duration::from_millis(800));
    let mut r = Resampler::new(rate);
    let mut ch = Chunker::default();
    let mut audio: Vec<i16> = Vec::new();
    for block in samples.chunks(rate as usize / 100) {
        audio.extend(r.process(block).into_iter().map(to_i16));
    }
    audio.extend(std::iter::repeat_n(0i16, 24_000)); // a second of silence ends the utterance
    for c in ch.push(&audio) {
        h.send(ToSession::Audio(c));
        std::thread::sleep(Duration::from_millis(40)); // real time, like the microphone
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut voice = 0usize;
    while Instant::now() < deadline {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(300)) {
            match e {
                UiEvent::Voice(v) => voice += v.len(),
                e => {
                    let s = serde_json::to_string(&e).unwrap();
                    println!("{}", if s.len() > 200 { &s[..200] } else { &s });
                }
            }
        }
    }
    println!("agent voice bytes: {voice}");
    h.send(ToSession::LiveStop);
    std::thread::sleep(Duration::from_millis(300));
}
