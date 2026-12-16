//! Push-to-talk audio: the microphone as 24 kHz mono PCM16 in 40 ms chunks,
//! the format the brain transcribes (media kind 2). The microphone is open
//! only while the talk shortcut is held; nothing is recorded otherwise.

use std::sync::mpsc::{Receiver, Sender, channel};

pub const RATE: u32 = 24_000;
/// 40 ms at 24 kHz, as on macOS (PCMChunker).
pub const CHUNK_SAMPLES: usize = (RATE as usize) * 40 / 1000;

/// Collects samples and emits fixed-size little-endian PCM16 chunks.
#[derive(Debug, Default)]
pub struct Chunker {
    pending: Vec<i16>,
}

impl Chunker {
    pub fn push(&mut self, samples: &[i16]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= CHUNK_SAMPLES {
            let rest = self.pending.split_off(CHUNK_SAMPLES);
            out.push(le_bytes(&std::mem::replace(&mut self.pending, rest)));
        }
        out
    }

    /// What is left when the talk key goes up (shorter than a chunk).
    pub fn flush(&mut self) -> Option<Vec<u8>> {
        (!self.pending.is_empty()).then(|| le_bytes(&std::mem::take(&mut self.pending)))
    }
}

fn le_bytes(s: &[i16]) -> Vec<u8> {
    s.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Mono, any rate -> 24 kHz, by linear interpolation. Keeps its position
/// between calls so chunk boundaries do not click. Good enough for speech.
#[derive(Debug)]
pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    /// Any rate -> 24 kHz (the microphone).
    pub fn new(from_rate: u32) -> Self {
        Self::between(from_rate, RATE)
    }

    /// Any rate -> any rate (the Live voice, 24 kHz -> the speakers).
    pub fn between(from_rate: u32, to_rate: u32) -> Self {
        Resampler { step: from_rate as f64 / to_rate.max(1) as f64, pos: 0.0, last: 0.0 }
    }

    /// `pos` is the next output time in input samples, relative to this
    /// block: index -1 is the previous block's last sample.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let n = input.len();
        let mut out = Vec::with_capacity((n as f64 / self.step) as usize + 2);
        let at = |i: isize, last: f32| if i < 0 { last } else { input[i as usize] };
        while n > 0 && self.pos <= (n - 1) as f64 {
            let i = self.pos.floor() as isize;
            let frac = (self.pos - i as f64) as f32;
            let a = at(i, self.last);
            let b = if ((i + 1) as usize) < n { input[(i + 1) as usize] } else { a };
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        if let Some(&l) = input.last() {
            self.last = l;
            self.pos -= n as f64;
        }
        out
    }
}

pub fn to_i16(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
}

/// Root mean square of a block, 0..1, for the listening level.
pub fn level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt().min(1.0)
}

/// What the microphone thread hands back.
pub enum MicEvent {
    Chunk(Vec<u8>),
    Level(f32),
    Error(String),
    /// The talk key went up and the tail was flushed.
    Closed,
}

/// An open microphone. Dropping it (or `stop`) closes the device.
pub struct Mic {
    stop: Sender<()>,
}

impl Mic {
    pub fn stop(self) {
        let _ = self.stop.send(());
    }
}

/// Microphones by name; the first is the Windows default.
pub fn input_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());
    let mut names: Vec<String> = host
        .input_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    if let Some(d) = default {
        names.retain(|n| *n != d);
        names.insert(0, d);
    }
    names
}

/// Open the microphone (`device` by name, None = the Windows default) on its
/// own thread. Chunks, levels and errors arrive on the returned receiver.
pub fn open(device: Option<String>) -> (Mic, Receiver<MicEvent>) {
    let (tx, rx) = channel();
    let (stop_tx, stop_rx) = channel::<()>();
    std::thread::Builder::new()
        .name("freefall-mic".into())
        .spawn(move || {
            if let Err(e) = run_mic(device, &tx, &stop_rx) {
                let _ = tx.send(MicEvent::Error(e));
            }
            let _ = tx.send(MicEvent::Closed);
        })
        .expect("mic thread");
    (Mic { stop: stop_tx }, rx)
}

fn run_mic(device: Option<String>, tx: &Sender<MicEvent>, stop: &Receiver<()>) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = match device.filter(|d| !d.is_empty()) {
        Some(name) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().is_ok_and(|n| n == name))
            .or_else(|| host.default_input_device()),
        None => host.default_input_device(),
    }
    .ok_or("No microphone found. Connect one, or check Windows Settings > Privacy > Microphone.")?;
    let config = dev.default_input_config().map_err(|e| format!("Microphone: {e}"))?;
    let channels = config.channels() as usize;
    let rate = config.sample_rate().0;
    let (pcm_tx, pcm_rx) = channel::<Vec<f32>>();
    let err_tx = tx.clone();
    let on_err = move |e: cpal::StreamError| {
        let _ = err_tx.send(MicEvent::Error(format!("Microphone: {e}")));
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&dev, &config.into(), channels, pcm_tx, on_err),
        cpal::SampleFormat::I16 => build::<i16>(&dev, &config.into(), channels, pcm_tx, on_err),
        cpal::SampleFormat::U16 => build::<u16>(&dev, &config.into(), channels, pcm_tx, on_err),
        other => return Err(format!("Microphone sample format {other} is not supported")),
    }?;
    stream.play().map_err(|e| format!("Microphone: {e}"))?;
    let mut resampler = Resampler::new(rate);
    let mut chunker = Chunker::default();
    loop {
        let stopping = stop.try_recv().is_ok();
        while let Ok(block) = pcm_rx.try_recv() {
            let _ = tx.send(MicEvent::Level(level(&block)));
            let s: Vec<i16> = resampler.process(&block).into_iter().map(to_i16).collect();
            for c in chunker.push(&s) {
                let _ = tx.send(MicEvent::Chunk(c));
            }
        }
        if stopping {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    drop(stream);
    if let Some(tail) = chunker.flush() {
        let _ = tx.send(MicEvent::Chunk(tail));
    }
    Ok(())
}

fn build<T>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    out: Sender<Vec<f32>>,
    on_err: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    use cpal::traits::DeviceTrait;
    dev.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            // Mono: the average of the channels.
            let mono: Vec<f32> = data
                .chunks(channels.max(1))
                .map(|f| f.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / f.len() as f32)
                .collect();
            let _ = out.send(mono);
        },
        on_err,
        None,
    )
    .map_err(|e| format!("Microphone: {e}"))
}

/// Little-endian PCM16 -> samples in -1..1 (a trailing odd byte is dropped).
pub fn pcm16_to_f32(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
}

enum PlayerMsg {
    Pcm(Vec<u8>),
    Flush,
}

/// The Live model's voice: 24 kHz mono PCM16 to the default speakers.
/// Dropping it closes the device; `flush` silences what is queued (the user
/// talks over the model, or Esc).
pub struct Player {
    tx: Sender<PlayerMsg>,
}

impl Player {
    pub fn start() -> Player {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("freefall-voice".into())
            .spawn(move || {
                if let Err(e) = run_player(rx) {
                    eprintln!("glidewise: voice output: {e}");
                }
            })
            .expect("voice thread");
        Player { tx }
    }

    pub fn play(&self, pcm16: Vec<u8>) {
        let _ = self.tx.send(PlayerMsg::Pcm(pcm16));
    }

    pub fn flush(&self) {
        let _ = self.tx.send(PlayerMsg::Flush);
    }
}

fn run_player(rx: Receiver<PlayerMsg>) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    let dev = cpal::default_host().default_output_device().ok_or("no speakers")?;
    let config = dev.default_output_config().map_err(|e| e.to_string())?;
    let channels = config.channels() as usize;
    let rate = config.sample_rate().0;
    let buf: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::new()));
    let b = buf.clone();
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => out_stream::<f32>(&dev, &config.into(), channels, b),
        cpal::SampleFormat::I16 => out_stream::<i16>(&dev, &config.into(), channels, b),
        cpal::SampleFormat::U16 => out_stream::<u16>(&dev, &config.into(), channels, b),
        other => return Err(format!("speaker sample format {other} is not supported")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    let mut rs = Resampler::between(RATE, rate);
    for msg in rx {
        match msg {
            PlayerMsg::Pcm(p) => {
                let s = rs.process(&pcm16_to_f32(&p));
                let mut q = buf.lock().unwrap();
                q.extend(s);
                let cap = rate as usize * 30; // never more than 30 s queued
                while q.len() > cap {
                    q.pop_front();
                }
            }
            PlayerMsg::Flush => buf.lock().unwrap().clear(),
        }
    }
    drop(stream);
    Ok(())
}

fn out_stream<T>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    buf: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<f32>>>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;
    dev.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut q = buf.lock().unwrap();
            for frame in data.chunks_mut(channels.max(1)) {
                let v = q.pop_front().unwrap_or(0.0);
                for s in frame.iter_mut() {
                    *s = T::from_sample(v);
                }
            }
        },
        |e| eprintln!("glidewise: voice output: {e}"),
        None,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_decodes_and_resamples_to_the_speakers() {
        assert_eq!(pcm16_to_f32(&[0, 64, 0, 192, 7]), [0.5, -0.5]);
        let mut r = Resampler::between(24_000, 48_000);
        assert_eq!(r.process(&[0.0, 1.0]).len(), 3, "about twice the samples");
    }

    #[test]
    fn chunks_are_40_ms_little_endian() {
        let mut c = Chunker::default();
        assert!(c.push(&[1; 500]).is_empty());
        let out = c.push(&[2; 1000]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), CHUNK_SAMPLES * 2);
        assert_eq!(&out[0][..2], &1i16.to_le_bytes());
        assert_eq!(c.flush().unwrap().len(), (1500 - CHUNK_SAMPLES) * 2);
        assert!(c.flush().is_none());
    }

    #[test]
    fn resampling_keeps_the_duration() {
        let mut r = Resampler::new(48_000);
        let mut n = 0;
        for _ in 0..100 {
            n += r.process(&vec![0.25; 480]).len(); // 10 ms blocks
        }
        // one second in, one second (24 000 samples) out, within a sample
        assert!((n as i64 - 24_000).abs() <= 2, "{n}");
        let mut same = Resampler::new(24_000);
        assert_eq!(same.process(&[0.0, 0.5, 1.0, 0.5]), [0.0, 0.5, 1.0, 0.5]);
        assert_eq!(same.process(&[0.25]), [0.25]);
        let mut up = Resampler::new(12_000);
        assert_eq!(up.process(&[0.0, 1.0]), [0.0, 0.5, 1.0]);
        assert_eq!(up.process(&[0.0]), [0.5, 0.0], "interpolates across the block edge");
    }

    #[test]
    fn samples_clamp_and_level_is_rms() {
        assert_eq!(to_i16(2.0), i16::MAX);
        assert_eq!(to_i16(-2.0), -i16::MAX);
        assert_eq!(level(&[]), 0.0);
        assert!((level(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
    }
}
