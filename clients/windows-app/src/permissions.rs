//! The onboarding permissions page on Windows. Windows has no Accessibility or
//! Screen Recording prompt for desktop apps, so the page checks what can
//! actually block Glidewise:
//! - screen capture works (a local test grab; nothing is sent anywhere),
//! - the microphone privacy switches allow desktop apps (for push to talk),
//! - and it says plainly that windows running as administrator are out of
//!   reach (Windows blocks input and hooks from a normal app into them).

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    /// A Windows Settings page that fixes it.
    pub fix: Option<&'static str>,
}

/// The consent value under `CapabilityAccessManager\ConsentStore\microphone`:
/// "Deny" blocks; anything else (or nothing) allows.
pub fn consent_allows(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.eq_ignore_ascii_case("deny"))
}

#[cfg(windows)]
fn read_value(root: windows::Win32::System::Registry::HKEY, path: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::{HSTRING, w};
    let mut buf = vec![0u16; 64];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(root, &HSTRING::from(path), w!("Value"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    if r.is_err() {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

#[cfg(windows)]
pub fn microphone_allowed() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const BASE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
    let device = read_value(HKEY_LOCAL_MACHINE, BASE);
    let user = read_value(HKEY_CURRENT_USER, BASE);
    let desktop = read_value(HKEY_CURRENT_USER, &format!("{BASE}\\NonPackaged"));
    [device, user, desktop].iter().all(|v| consent_allows(v.as_deref()))
}

#[cfg(not(windows))]
pub fn microphone_allowed() -> bool {
    false
}

/// One local test grab of the primary display, on its own thread (COM). The
/// frame is dropped at once; nothing is sent.
#[cfg(windows)]
pub fn capture_check() -> Result<String, String> {
    std::thread::spawn(|| {
        use freefall_client_core::backend::Capture;
        use freefall_client_core::privacy::{CaptureScope, plan_capture};
        use freefall_windows::win;
        win::init()?;
        let mut c = win::capture::WinCapture::new(None)?;
        let bounds = c.display_bounds(1).ok_or("no display")?;
        let plan = plan_capture(&CaptureScope::FullScreen { display: 1 }, bounds, &[]).map_err(|e| format!("{e:?}"))?;
        c.grab(1, &plan)?; // dropped at once
        Ok(format!("{} × {} display", bounds[2] as u32, bounds[3] as u32))
    })
    .join()
    .map_err(|_| "the capture check crashed".to_string())?
}

#[cfg(not(windows))]
pub fn capture_check() -> Result<String, String> {
    Err("Windows only".into())
}

pub fn checks() -> Vec<Check> {
    let capture = capture_check();
    let mic = microphone_allowed();
    vec![
        Check {
            id: "capture",
            name: "Screen capture",
            ok: capture.is_ok(),
            detail: match capture {
                Ok(d) => format!(
                    "Works ({d}). While Glidewise shares your screen, Windows draws a yellow border around it."
                ),
                Err(e) => format!("Glidewise could not capture the screen: {e}. Windows 10 version 1903 or later is needed."),
            },
            fix: None,
        },
        Check {
            id: "microphone",
            name: "Microphone",
            ok: mic,
            detail: if mic {
                "Desktop apps may use the microphone (needed for push to talk).".into()
            } else {
                "Windows blocks the microphone for desktop apps. Turn on \"Microphone access\" and \"Let desktop apps access your microphone\".".into()
            },
            fix: Some("ms-settings:privacy-microphone"),
        },
        Check {
            id: "admin",
            name: "Apps run as administrator",
            ok: true,
            detail: "Windows keeps Glidewise out of windows that run as administrator: it cannot act in them, and Esc twice does not reach it while one is in front. Click another window first.".into(),
            fix: None,
        },
    ]
}

/// Open a Windows Settings page from a fixed list (never a page text asked for).
pub fn open_settings_page(uri: &str) -> Result<(), String> {
    const ALLOWED: [&str; 2] = ["ms-settings:privacy-microphone", "ms-settings:privacy-webcam"];
    if !ALLOWED.contains(&uri) {
        return Err("unknown settings page".into());
    }
    std::process::Command::new("explorer.exe").arg(uri).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_deny_blocks() {
        assert!(consent_allows(None));
        assert!(consent_allows(Some("Allow")));
        assert!(!consent_allows(Some("Deny")));
        assert!(!consent_allows(Some("deny")));
    }

    #[test]
    fn only_known_settings_pages_open() {
        assert!(open_settings_page("ms-settings:privacy").is_err());
        assert!(open_settings_page("calc.exe").is_err());
    }
}
