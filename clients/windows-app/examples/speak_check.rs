//! Speaks one line with the Windows voice, and prints the talk shortcut this
//! PC's keyboards get by default.
fn main() {
    use freefall_app::{shortcuts, speech};
    let langs = shortcuts::installed_layout_languages();
    println!("keyboard layouts: {:04x?} -> talk shortcut {}", langs, shortcuts::display(shortcuts::default_talk(&langs)));
    let s = speech::Speaker::start(0.5);
    s.say("Glidewise can now speak its replies on Windows.");
    std::thread::sleep(std::time::Duration::from_secs(4));
    println!("spoke one line");
}
