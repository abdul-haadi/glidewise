//! Step-by-step check of the native Windows backends, each step logged before
//! it runs, so a crash names its call. Captures one frame; injects nothing.
//! `diag twice`: build the backends on one thread, drop them, then again on a
//! second thread (what the e2e tests do one test after another).
#[cfg(windows)]
fn main() {
    use freefall_client_core::backend::Capture;
    use freefall_client_core::privacy::{self, CaptureScope};
    use freefall_windows::win;
    let twice = std::env::args().any(|a| a == "twice");
    let round = |n: u32| {
        let step = |s: &str| eprintln!("diag {n}: {s}");
        step("init");
        win::init().unwrap();
        step("jpeg");
        drop(win::jpeg::Jpeg::new().unwrap());
        step("uia");
        drop(win::ax::WinAx::new(false).unwrap());
        step("capture new");
        let mut c = win::capture::WinCapture::new(None).unwrap();
        step("bounds");
        let bounds = c.display_bounds(1).unwrap();
        let plan = privacy::plan_capture(&CaptureScope::FullScreen { display: 1 }, bounds, &[]).unwrap();
        step("grab");
        let f = c.grab(1, &plan).unwrap();
        step(&format!("frame {}x{}", f.width, f.height));
        step("backends()");
        let b = win::backends(None, false).unwrap();
        step("drop");
        drop(b);
        drop(c);
        step("done");
    };
    if twice {
        std::thread::spawn(move || round(1)).join().unwrap();
        std::thread::spawn(move || round(2)).join().unwrap();
    } else {
        round(1);
    }
}

#[cfg(not(windows))]
fn main() {}
