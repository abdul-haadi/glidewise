//! M4 voice checks without a key:
//! 1. The real microphone opens, gives 40 ms chunks and levels (one second,
//!    nothing sent anywhere).
//! 2. A speech recording (a WAV from tests/fixtures) goes through the app's
//!    resampler, chunker and session into a brain with a fake speech-to-text,
//!    then input.audio.end: the brain must start the spoken task.
//! Usage: voice_check <wav> [ws-url]
use freefall_app::audio::{self, Chunker, MicEvent, Resampler, to_i16};
use freefall_app::session::{self, Mode, Opts, ToSession, UiEvent};
use std::time::{Duration, Instant};

fn read_wav(path: &str) -> (u32, u16, Vec<f32>) {
    let b = std::fs::read(path).expect("wav");
    assert_eq!(&b[..4], b"RIFF");
    let (mut i, mut rate, mut ch, mut bits) = (12usize, 0u32, 0u16, 0u16);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " {
            ch = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            assert_eq!(bits, 16, "PCM16 only");
            let s: Vec<f32> = body
                .chunks_exact(2)
                .map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.0)
                .collect::<Vec<_>>()
                .chunks(ch as usize)
                .map(|f| f.iter().sum::<f32>() / f.len() as f32)
                .collect();
            return (rate, ch, s);
        }
        i += 8 + len + (len & 1);
    }
    panic!("no data chunk")
}

fn main() {
    let mut args = std::env::args().skip(1);
    let wav = args.next().expect("usage: voice_check <wav> [ws-url]");
    let url = args.next().unwrap_or_else(|| "ws://127.0.0.1:8799/v1/session".into());

    // 1. The real microphone, one second.
    println!("microphones: {:?}", audio::input_devices());
    let (mic, rx) = audio::open(None);
    let start = Instant::now();
    let (mut chunks, mut bytes, mut peak) = (0, 0, 0f32);
    let mut closed = false;
    while start.elapsed() < Duration::from_millis(1000) {
        while let Ok(e) = rx.try_recv() {
            match e {
                MicEvent::Chunk(c) => {
                    chunks += 1;
                    bytes += c.len()
                }
                MicEvent::Level(l) => peak = peak.max(l),
                MicEvent::Error(e) => println!("mic error: {e}"),
                MicEvent::Closed => closed = true,
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    mic.stop();
    for e in rx.iter() {
        if let MicEvent::Chunk(c) = e {
            chunks += 1;
            bytes += c.len();
        }
    }
    println!("mic: {chunks} chunks, {:.2} s of 24 kHz audio, peak level {peak:.3}, closed early: {closed}", bytes as f64 / 48_000.0);

    // 2. A recording through the app's pipeline into the brain.
    let (rate, ch, samples) = read_wav(&wav);
    let mut r = Resampler::new(rate);
    let mut chunker = Chunker::default();
    let mut out = Vec::new();
    for block in samples.chunks(rate as usize / 100) {
        let s: Vec<i16> = r.process(block).into_iter().map(to_i16).collect();
        out.extend(chunker.push(&s));
    }
    out.extend(chunker.flush());
    println!("wav: {rate} Hz, {ch} ch, {:.2} s -> {} chunks", samples.len() as f64 / rate as f64, out.len());
    let (tx, events) = std::sync::mpsc::channel();
    let h = session::spawn(
        Opts { brain_url: url, mode: Mode::DryRun, drive_consent: false, private: None, countdown: 3, draw: false },
        move |e| {
            let _ = tx.send(e);
        },
    );
    for c in out {
        h.send(ToSession::Audio(c));
    }
    h.send(ToSession::AudioEnd(Some((100.0, 100.0))));
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(e) = events.recv_timeout(Duration::from_millis(300)) {
            println!("{}", serde_json::to_string(&e).unwrap());
            if matches!(&e, UiEvent::Task { state, .. } if state == "done") || matches!(e, UiEvent::Ended { .. }) {
                break;
            }
        }
    }
}
