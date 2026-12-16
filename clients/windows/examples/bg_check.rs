//! Live check for Background mode with no app chosen: `open "Notepad"`,
//! find the window it opened, and type into it without moving the pointer
//! or taking focus. Prints the pid it typed into (the caller closes it).
#[cfg(windows)]
fn main() {
    use freefall_client_core::backend::Input;
    use freefall_client_core::plan::PlannedEvent;
    use freefall_client_core::protocol::Mode;
    use freefall_windows::win;
    win::init().unwrap();
    let mut input = win::input::WinInput::default();
    println!("open: {:?}", input.open("Notepad"));
    let t = input.opened_app();
    println!("opened app: {t:?} {:?}", t.and_then(|t| win::probe::image_path(t.pid)));
    let Some(t) = t else { return };
    std::thread::sleep(std::time::Duration::from_millis(500));
    let events = [PlannedEvent::Unicode {
        text: "hello from Glidewise".into(),
    }];
    println!("type: {:?}", input.post(&events, Mode::Background, Some(t)));
    println!("pid={}", t.pid);
}

#[cfg(not(windows))]
fn main() {}
