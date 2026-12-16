//! App settings: one JSON file, `%APPDATA%\Glidewise\settings.json`.
//! Defaults match the macOS app. Unknown or missing fields fall back to the
//! default, so an older or newer file never stops the app from starting.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::brain;
use crate::disclosure::Consent;

pub const LIVE_DEFAULT: &str = "gemini-live:gemini-4-live";
const LIVE_VENDORS: [&str; 5] = ["gemini-live", "gemini", "openai-realtime", "realtime", "openai"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    DryRun,
    #[default]
    Background,
    Drive,
    Guide,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub brain_url: String,
    pub auto_start_brain: bool,
    pub provider: String,
    pub model: String,
    pub live_provider: String,
    pub mode: Mode,
    pub drive_consent: bool,
    pub confirm_risky: bool,
    pub countdown: u8,
    pub show_buddy: bool,
    pub follow_cursor: bool,
    pub voice_on: bool,
    pub voice_local: bool,
    pub voice_language: String,
    pub speech_model: String,
    pub update_daily: bool,
    pub onboarded: bool,
    /// Private mode: the executable name of the one app Glidewise sees ("" = full screen).
    pub private_app: String,
    /// The companies named in the disclosure the user accepted.
    pub consent: Consent,
    /// Where a first run left off (onboarding resumes there).
    pub onboarding_step: Option<crate::onboarding::Step>,
    /// Push to talk (hold). "" = the default for this PC's keyboards.
    pub talk_shortcut: String,
    /// The command box.
    pub open_shortcut: String,
    /// Microphone by name; "" = the Windows default.
    pub mic_device: String,
    /// Spoken replies: 0..1, 0.5 is normal speed.
    pub speech_rate: f64,
    /// Memory of recent tasks and stated preferences, sent to the planner.
    pub memory_on: bool,
    /// When the daily update check last ran (seconds since 1970).
    pub last_update_check: u64,
}

/// Live models the app offers (brain vendor:model).
pub const LIVE_CHOICES: [(&str, &str); 2] =
    [("gemini-live:gemini-4-live", "Gemini Live (Google)"), ("openai-realtime:gpt-realtime-2.1", "OpenAI Realtime")];

impl Default for Settings {
    fn default() -> Self {
        Self {
            brain_url: brain::DEFAULT_BRAIN_URL.into(),
            auto_start_brain: true,
            provider: "OpenAI".into(),
            model: "gpt-6-luna".into(),
            live_provider: LIVE_DEFAULT.into(),
            mode: Mode::Background,
            drive_consent: false,
            confirm_risky: true,
            // Longer than the Mac's 3 s: on Windows the pill opens beside where
            // Glidewise acts, often away from where the user is looking.
            countdown: 10,
            show_buddy: true,
            follow_cursor: true,
            voice_on: false,
            voice_local: false,
            voice_language: String::new(),
            speech_model: String::new(),
            update_daily: false,
            onboarded: false,
            private_app: String::new(),
            consent: Consent::default(),
            onboarding_step: None,
            talk_shortcut: String::new(),
            open_shortcut: crate::shortcuts::DEFAULT_OPEN.into(),
            mic_device: String::new(),
            speech_rate: 0.5,
            memory_on: true,
            last_update_check: 0,
        }
    }
}

/// Speech-to-text languages offered in Settings > Voice (Whisper codes).
pub const LANGUAGES: [&str; 11] = ["en", "es", "fr", "de", "pt", "ar", "hi", "zh", "ja", "ko", "ru"];

impl Settings {
    /// Clamp and repair values a hand-edited file could break.
    pub fn sanitized(mut self) -> Self {
        let d = Settings::default();
        if !brain::valid_session_url(&self.brain_url) {
            self.brain_url = d.brain_url;
        }
        self.provider = brain::provider(&self.provider).name.into();
        self.countdown = self.countdown.clamp(1, 10);
        let vendor = self.live_provider.split(':').next().unwrap_or("").to_ascii_lowercase();
        if !LIVE_VENDORS.contains(&vendor.as_str()) {
            self.live_provider = d.live_provider;
        }
        if !self.voice_language.is_empty() && !LANGUAGES.contains(&self.voice_language.as_str()) {
            self.voice_language.clear();
        }
        if !self.talk_shortcut.is_empty() {
            self.talk_shortcut = crate::shortcuts::normalize(&self.talk_shortcut).unwrap_or_default();
        }
        self.open_shortcut = crate::shortcuts::normalize(&self.open_shortcut)
            .unwrap_or_else(|_| crate::shortcuts::DEFAULT_OPEN.into());
        if self.open_shortcut == self.talk_shortcut {
            self.open_shortcut = crate::shortcuts::DEFAULT_OPEN.into();
        }
        if !self.speech_rate.is_finite() {
            self.speech_rate = 0.5;
        }
        self.speech_rate = self.speech_rate.clamp(0.0, 1.0);
        self.mic_device = self.mic_device.chars().filter(|c| !c.is_control()).take(200).collect();
        // An executable name only: never a path or an argument.
        let app = self.private_app.trim();
        if app.is_empty() || app.len() > 64 || !app.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c)) {
            self.private_app.clear();
        } else {
            self.private_app = app.to_string();
        }
        self
    }

    pub fn provider_spec(&self) -> String {
        brain::spec(&self.provider, &self.model)
    }

    /// Extra `serve` flags. Only known values pass, so a stored value can
    /// never inject another flag.
    pub fn serve_arguments(&self) -> Vec<String> {
        let mut out = Vec::new();
        let model = self.speech_model.trim();
        if !model.is_empty() && model.chars().all(|c| c.is_ascii_alphanumeric() || ":.-_".contains(c)) && !model.starts_with('-') {
            out.extend(["--stt".to_string(), model.to_string()]);
        } else if self.voice_local {
            out.extend(["--stt".to_string(), "whisper-local".to_string()]);
        }
        if LANGUAGES.contains(&self.voice_language.as_str()) {
            out.extend(["--stt-language".to_string(), self.voice_language.clone()]);
        }
        out
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .unwrap_or_default()
            .sanitized()
    }

    /// Write to a temp file, then replace, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).expect("settings serialize"))?;
        std::fs::rename(&tmp, path)
    }
}

/// `%APPDATA%\Glidewise` (roaming: settings, history), `%LOCALAPPDATA%\Glidewise` (logs).
pub fn roaming_dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Glidewise")
}

pub fn local_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Glidewise")
}

pub fn settings_path() -> PathBuf {
    roaming_dir().join("settings.json")
}

pub fn brain_log_path() -> PathBuf {
    local_dir().join("Logs").join("brain.log")
}

pub fn install_path() -> PathBuf {
    roaming_dir().join("brain.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_mac_app() {
        let s = Settings::default();
        assert_eq!(s.provider, "OpenAI");
        assert_eq!(s.mode, Mode::Background);
        assert!(s.auto_start_brain && s.confirm_risky && !s.drive_consent && !s.voice_on);
        assert_eq!(s.provider_spec(), "openai:gpt-6-luna");
    }

    #[test]
    fn a_broken_file_is_repaired_not_fatal() {
        let s: Settings = serde_json::from_str(
            r#"{"brain_url":"http://x","countdown":99,"provider":"nope","live_provider":"evil:x","voice_language":"--x","mode":"drive","extra":1}"#,
        )
        .unwrap();
        let s = s.sanitized();
        assert_eq!(s.brain_url, brain::DEFAULT_BRAIN_URL);
        assert_eq!(s.countdown, 10);
        assert_eq!(s.provider, "OpenRouter");
        assert_eq!(s.live_provider, LIVE_DEFAULT);
        assert_eq!(s.voice_language, "");
        assert_eq!(s.mode, Mode::Drive);
    }

    #[test]
    fn serve_arguments_never_inject_flags() {
        let mut s = Settings { voice_local: true, voice_language: "fr".into(), ..Default::default() };
        assert_eq!(s.serve_arguments(), ["--stt", "whisper-local", "--stt-language", "fr"]);
        s.speech_model = "parakeet:v3".into();
        assert_eq!(s.serve_arguments()[..2], ["--stt", "parakeet:v3"]);
        s.speech_model = "--provider x".into();
        assert_eq!(s.serve_arguments()[..2], ["--stt", "whisper-local"]);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("ff-settings-{}", std::process::id()));
        let p = dir.join("settings.json");
        let s = Settings { provider: "Anthropic".into(), countdown: 5, ..Default::default() };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        let _ = std::fs::remove_dir_all(dir);
    }
}
