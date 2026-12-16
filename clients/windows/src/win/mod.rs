//! The real Windows backends. Compiled on Windows only; every decision they
//! make lives in the OS-neutral modules next to this one, tested on any OS.

pub mod ax;
pub mod capture;
pub mod input;
pub mod jpeg;
pub mod launch;
pub mod monitor;
pub mod probe;

use freefall_client_core::backend::Backends;
use freefall_client_core::privacy::TargetBinding;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

use crate::winlist;

/// On every thread that runs a session (once per thread is enough; more is
/// harmless): per-monitor DPI awareness (every coordinate is a physical pixel)
/// and the COM multithreaded apartment.
///
/// The MTA is pinned for the life of the process with `CoIncrementMTAUsage`.
/// windows-rs caches WinRT activation factories (GraphicsCaptureSession, ...)
/// in process-wide statics; without the pin, the MTA is torn down when the
/// last thread in it exits, those cached factories point into a dead
/// apartment, and the next session on a new thread crashes with an access
/// violation in `WinCapture::new`. Found on a real desktop: the e2e tests run
/// one test per thread, and the tray app runs one session thread per task.
pub fn init() -> Result<(), String> {
    static MTA: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    // SAFETY: process-wide settings, called before any window or COM object.
    unsafe {
        MTA.get_or_init(|| {
            // Fails when already set (by a manifest): fine either way.
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // The cookie is never passed to CoDecrementMTAUsage: the pin lasts
            // until the process exits.
            CoIncrementMTAUsage().map(|_| ()).map_err(|e| format!("COM MTA: {e}"))
        })
        .clone()?;
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() {
            return Err(format!("COM: {}", windows::core::Error::from(hr)));
        }
    }
    Ok(())
}

/// The app instance for `--private NAME`: the process of the topmost visible
/// window whose executable is NAME.exe.
pub fn find_target(name: &str) -> Result<TargetBinding, String> {
    winlist::find_target(&probe::windows(), name, &probe::image_path)
}

/// Capture, UI Automation, input and the process probe. `target` is the
/// bound instance in Private mode; None for full screen.
pub fn backends(target: Option<TargetBinding>, background: bool) -> Result<Backends, String> {
    Ok(Backends {
        capture: Box::new(capture::WinCapture::new(target)?),
        ax: Box::new(ax::WinAx::new(background)?),
        input: Box::new(input::WinInput::default()),
        probe: Box::new(probe::WinProbe),
    })
}
