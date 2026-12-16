//! Global shortcuts: push to talk (hold) and the command box. Stored as
//! accelerator strings the global-shortcut plugin reads ("ctrl+space").
//!
//! Defaults as on macOS (⌃Space to talk), moved to Ctrl+Alt+Space when a
//! Chinese, Japanese or Korean keyboard is installed, because Windows input
//! methods use Ctrl+Space to switch input mode.

pub const DEFAULT_TALK: &str = "ctrl+space";
pub const FALLBACK_TALK: &str = "ctrl+alt+space";
pub const DEFAULT_OPEN: &str = "ctrl+shift+space";

const MODIFIERS: [&str; 4] = ["ctrl", "alt", "shift", "super"];

/// Windows keeps these for itself, or they break typing everywhere.
const RESERVED: [&str; 8] =
    ["alt+tab", "alt+f4", "ctrl+alt+delete", "ctrl+escape", "alt+space", "ctrl+alt+tab", "ctrl+shift+escape", "alt+escape"];

/// "Shift+Ctrl+ Space" -> "ctrl+shift+space": modifiers in a fixed order,
/// then one key. Err with plain words when it cannot be a global shortcut.
pub fn normalize(accel: &str) -> Result<String, String> {
    let parts: Vec<String> =
        accel.split('+').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect();
    let mods: Vec<&str> = MODIFIERS.iter().copied().filter(|m| parts.iter().any(|p| p == m || alias(p) == *m)).collect();
    let keys: Vec<&String> = parts.iter().filter(|p| !MODIFIERS.contains(&alias(p))).collect();
    let [key] = keys.as_slice() else {
        return Err("Use one key with Ctrl or Alt, for example Ctrl+Space.".into());
    };
    if !mods.contains(&"ctrl") && !mods.contains(&"alt") {
        return Err("A shortcut needs Ctrl or Alt, so it does not get in the way of typing.".into());
    }
    if mods.contains(&"super") {
        return Err("Windows keeps the Windows key shortcuts for itself. Use Ctrl or Alt.".into());
    }
    let valid_key = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric())
        || matches!(key.as_str(), "space" | "enter" | "tab" | "backquote" | "slash" | "period" | "comma" | "semicolon")
        || (key.starts_with('f') && key[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)));
    if !valid_key {
        return Err(format!("{key} cannot be used in a shortcut."));
    }
    let out = mods.iter().map(|m| m.to_string()).chain(std::iter::once((*key).clone())).collect::<Vec<_>>().join("+");
    if RESERVED.contains(&out.as_str()) {
        return Err("Windows uses that shortcut itself.".into());
    }
    Ok(out)
}

fn alias(p: &str) -> &str {
    match p {
        "control" => "ctrl",
        "win" | "meta" | "cmd" | "windows" => "super",
        "option" => "alt",
        other => other,
    }
}

/// "ctrl+shift+space" -> "Ctrl+Shift+Space".
pub fn display(accel: &str) -> String {
    accel
        .split('+')
        .map(|p| {
            let mut c = p.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Primary language ids of the installed keyboard layouts that use an input
/// method with Ctrl+Space: Chinese 0x04, Japanese 0x11, Korean 0x12.
pub fn default_talk(layout_languages: &[u16]) -> &'static str {
    if layout_languages.iter().any(|l| matches!(l & 0x3ff, 0x04 | 0x11 | 0x12)) { FALLBACK_TALK } else { DEFAULT_TALK }
}

#[cfg(windows)]
pub fn installed_layout_languages() -> Vec<u16> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};
    let mut buf = [HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut buf)) } as usize;
    buf[..n.min(32)].iter().map(|h| (h.0 as usize & 0xffff) as u16).collect()
}

#[cfg(not(windows))]
pub fn installed_layout_languages() -> Vec<u16> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_refuses_what_breaks_typing() {
        assert_eq!(normalize("Shift+Control+ Space").unwrap(), "ctrl+shift+space");
        assert_eq!(normalize("alt+F9").unwrap(), "alt+f9");
        assert!(normalize("space").is_err(), "needs ctrl or alt");
        assert!(normalize("shift+a").is_err());
        assert!(normalize("win+a").is_err());
        assert!(normalize("ctrl+a+b").is_err());
        assert!(normalize("alt+tab").is_err());
        assert!(normalize("ctrl+escape").is_err());
        assert!(normalize("ctrl+volumeup").is_err());
    }

    #[test]
    fn cjk_keyboards_move_the_talk_key() {
        assert_eq!(default_talk(&[0x0409]), "ctrl+space");
        assert_eq!(default_talk(&[0x0409, 0x0411]), "ctrl+alt+space");
        assert_eq!(default_talk(&[0x0804]), "ctrl+alt+space");
        assert_eq!(display("ctrl+alt+space"), "Ctrl+Alt+Space");
    }
}
