//! Spoken replies: every `say` line is spoken as it arrives, with the Windows
//! voice (SAPI): on this PC, no key, no network. Off unless the user turns it
//! on (Settings > Voice). `stop` silences it at once (the talk shortcut, Esc
//! twice, the Stop button).

use std::sync::mpsc::{Sender, channel};

pub enum Say {
    Line(String),
    Stop,
    /// 0..1, 0.5 is normal speed (as on macOS).
    Rate(f64),
}

/// SAPI's rate runs from -10 to 10; 0.5 maps to 0.
pub fn sapi_rate(rate: f64) -> i32 {
    let r = if rate.is_finite() { rate.clamp(0.0, 1.0) } else { 0.5 };
    ((r - 0.5) * 20.0).round() as i32
}

/// Text a voice should not read out: command quoting and markdown marks.
pub fn speakable(text: &str) -> Option<String> {
    let t: String = text
        .chars()
        .filter(|c| !matches!(c, '*' | '`' | '#' | '_' | '<' | '>'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let t: String = t.chars().take(1000).collect();
    (!t.is_empty()).then_some(t)
}

pub struct Speaker {
    tx: Sender<Say>,
}

impl Speaker {
    pub fn start(rate: f64) -> Speaker {
        let (tx, rx) = channel::<Say>();
        std::thread::Builder::new()
            .name("freefall-speech".into())
            .spawn(move || imp::run(rx, rate))
            .expect("speech thread");
        Speaker { tx }
    }

    pub fn say(&self, text: &str) {
        if let Some(t) = speakable(text) {
            let _ = self.tx.send(Say::Line(t));
        }
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Say::Stop);
    }

    pub fn set_rate(&self, rate: f64) {
        let _ = self.tx.send(Say::Rate(rate));
    }
}

#[cfg(windows)]
mod imp {
    use super::{Say, sapi_rate};
    use std::sync::mpsc::Receiver;
    use windows::Win32::Media::Speech::{ISpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SpVoice};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::core::HSTRING;

    pub fn run(rx: Receiver<Say>, rate: f64) {
        // SAFETY: this thread's own COM apartment and voice.
        let voice: ISpVoice = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            match CoCreateInstance(&SpVoice, None, CLSCTX_ALL) {
                Ok(v) => v,
                Err(_) => return, // no voice installed: replies stay written
            }
        };
        unsafe {
            let _ = voice.SetRate(sapi_rate(rate));
        }
        for msg in rx {
            // SAFETY: a live voice; text is a valid wide string for the call.
            unsafe {
                match msg {
                    Say::Line(t) => {
                        let _ = voice.Speak(&HSTRING::from(t), (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None);
                    }
                    Say::Stop => {
                        let _ = voice.Speak(&HSTRING::new(), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None);
                    }
                    Say::Rate(r) => {
                        let _ = voice.SetRate(sapi_rate(r));
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn run(rx: std::sync::mpsc::Receiver<super::Say>, _: f64) {
        for _ in rx {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_maps_to_sapi() {
        assert_eq!(sapi_rate(0.5), 0);
        assert_eq!(sapi_rate(0.0), -10);
        assert_eq!(sapi_rate(1.0), 10);
        assert_eq!(sapi_rate(f64::NAN), 0);
        assert_eq!(sapi_rate(7.0), 10);
    }

    #[test]
    fn markup_is_not_read_out() {
        assert_eq!(speakable("**Done.** Opened `Notepad`").unwrap(), "Done. Opened Notepad");
        assert_eq!(speakable("  \n "), None);
    }
}
