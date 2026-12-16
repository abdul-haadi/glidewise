//! M6 live checks that change nothing: the Start menu apps and what common
//! names open, the app in front, and its focused element (never a value).
#[cfg(windows)]
fn main() {
    use freefall_client_core::backend::Accessibility;
    use freefall_client_core::privacy::ProcessProbe;
    use freefall_windows::{open, win};
    win::init().unwrap();
    let apps = win::launch::start_menu_apps().unwrap();
    println!("start menu apps: {}", apps.len());
    for name in [
        "notepad",
        "calculator",
        "paint",
        "edge",
        "chrome",
        "excel",
        "settings",
        "no-such-app",
        // Speech to text's versions of app names, and words that must open nothing.
        "cloud",
        "clawed",
        "crew",
        "note pad",
        "crome",
        "any other",
        "chrome profile ab",
        "the",
        "open",
        "new chat",
        "spotify",
        "spot a fly",
        "teams",
        "files",
        "photos",
        "mail",
        "music",
    ] {
        let hit = open::match_app(name, &apps).map(|(d, _)| d.as_str()).unwrap_or("-");
        println!("  open \"{name}\" -> {hit}");
    }
    // Everyday words in requests: print any that would open an app.
    let words = "close new chat message send search window folder file download document browser email video \
        picture tab page settings start menu desktop music profile account login password delete copy paste save \
        print share upload calendar meeting call phone note list task todo project report sheet slide game play \
        stop pause next back home help about type write read open run click scroll zoom other thing";
    let hits: Vec<String> = words
        .split_whitespace()
        .filter_map(|w| open::match_app(w, &apps).map(|(d, _)| format!("{w}->{d}")))
        .collect();
    println!("everyday words that open an app: {hits:?}");
    for name in [
        "Downloads",
        "https://example.com",
        "file:///C:/x",
        r"C:\Windows\notepad.exe",
    ] {
        println!("  classify {name:?} -> {:?}", open::classify(name));
    }
    let front = win::probe::WinProbe.frontmost();
    println!(
        "frontmost: {:?} {:?}",
        front,
        front.and_then(|t| win::probe::image_path(t.pid))
    );
    let mut ax = win::ax::WinAx::new(false).unwrap();
    println!("focus (any app): {:?}", ax.focus(None));
}

#[cfg(not(windows))]
fn main() {}
