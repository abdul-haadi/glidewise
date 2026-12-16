//! `open "name"` on Windows, decided here (pure, tested on any OS); the
//! Windows calls are in `win::launch`.
//!
//! As on macOS (GlidewiseCore/OpenTarget.swift): an http(s) or mailto link, a
//! plain folder (a well-known one by name, or an existing absolute path), or
//! an installed app by its Start menu name. Never a file or a program path:
//! apps are found only among what the Start menu lists (desktop and Store
//! apps), so a model cannot run an arbitrary executable.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Link(String),
    /// A well-known folder ("downloads") or an absolute path to check.
    KnownFolder(KnownFolder),
    Path(String),
    /// An app by name, matched against the Start menu's apps.
    App(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownFolder {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
}

pub const SCHEME_REFUSED: &str = "open_scheme_refused";
pub const INVALID_URL: &str = "open_invalid_url";
pub const NOT_FOUND: &str = "open_not_found";

/// Links: only http, https and mailto, no credentials, no control
/// characters, at most 200 characters. Another scheme is refused outright
/// (never looked up as an app name).
pub fn link(name: &str) -> Result<Option<String>, &'static str> {
    let t = name.trim();
    let Some((scheme, rest)) = t.split_once(':') else {
        return Ok(None);
    };
    let scheme_ok = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    // "C:\Users" is a drive, not a scheme.
    if !scheme_ok || (scheme.len() == 1 && (rest.starts_with('\\') || rest.starts_with('/'))) {
        return Ok(None);
    }
    let scheme = scheme.to_ascii_lowercase();
    if !["http", "https", "mailto"].contains(&scheme.as_str()) {
        return Err(SCHEME_REFUSED);
    }
    if t.chars().count() > 200 || t.contains('\\') || t.chars().any(char::is_control) || t.contains(char::is_whitespace)
    {
        return Err(INVALID_URL);
    }
    if scheme == "mailto" {
        let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
        let addr_ok = addr.split_once('@').is_some_and(|(u, h)| {
            !u.is_empty()
                && !u.contains(['/', ':', ',', ';', '&', '%'])
                && !h.is_empty()
                && h.chars().all(|c| c.is_alphanumeric() || ".-_".contains(c))
        });
        let query_ok = query.is_empty()
            || query.split('&').all(|kv| {
                kv.split_once('=')
                    .is_some_and(|(k, _)| ["subject", "body"].contains(&k.to_ascii_lowercase().as_str()))
            });
        return if addr_ok && query_ok {
            Ok(Some(t.to_string()))
        } else {
            Err(INVALID_URL)
        };
    }
    let Some(after) = rest.strip_prefix("//") else {
        return Err(INVALID_URL);
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return Err(INVALID_URL);
    }
    if let Some((_, port)) = authority.rsplit_once(':')
        && !authority.ends_with(']')
        && !port.parse::<u16>().is_ok_and(|p| p > 0)
    {
        return Err(INVALID_URL);
    }
    Ok(Some(t.to_string()))
}

pub fn known_folder(name: &str) -> Option<KnownFolder> {
    use KnownFolder::*;
    Some(match name.trim().to_lowercase().as_str() {
        "home" | "home folder" | "~" => Home,
        "desktop" => Desktop,
        "documents" | "my documents" => Documents,
        "downloads" => Downloads,
        "pictures" | "photos" => Pictures,
        "music" => Music,
        "videos" | "movies" => Videos,
        _ => return None,
    })
}

/// What `name` asks for. Err for a refused link.
pub fn classify(name: &str) -> Result<Target, &'static str> {
    let n = name.trim();
    if n.is_empty() || n.contains('\0') {
        return Err(NOT_FOUND);
    }
    if let Some(url) = link(n)? {
        return Ok(Target::Link(url));
    }
    if let Some(k) = known_folder(n) {
        return Ok(Target::KnownFolder(k));
    }
    let bytes = n.as_bytes();
    let absolute = (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || n.starts_with("\\\\");
    if absolute {
        return Ok(Target::Path(n.to_string()));
    }
    if n.contains(['\\', '/']) {
        return Err(NOT_FOUND);
    }
    Ok(Target::App(
        n.trim_end_matches(".exe").trim_end_matches(".EXE").to_string(),
    ))
}

/// The Start menu app for `name`: an exact name (case-insensitive) first,
/// then the only app whose name starts with it ("word" -> "Word"), then the
/// only one whose words include it ("paint" -> "Paint 3D" only if it is the
/// one), then the only one that sounds like it ([`sounds_like`]: speech to
/// text hears "Claude" as "cloud"). `apps` is (display name, parsing name).
pub fn match_app<'a>(name: &str, apps: &'a [(String, String)]) -> Option<&'a (String, String)> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    if let Some(a) = apps.iter().find(|(d, _)| d.to_lowercase() == want) {
        return Some(a);
    }
    let one = |hits: Vec<&'a (String, String)>| (hits.len() == 1).then(|| hits[0]);
    // Loose matches never pick an entry that changes or removes something
    // ("Uninstall Node.js", "VLC - reset preferences and cache files"):
    // those open only by their exact name.
    let apps: Vec<&'a (String, String)> = apps.iter().filter(|(d, _)| !changes_something(d)).collect();
    one(apps
        .iter()
        .copied()
        .filter(|(d, _)| d.to_lowercase().starts_with(&want))
        .collect())
    .or_else(|| {
        one(apps
            .iter()
            .copied()
            .filter(|(d, _)| d.to_lowercase().split_whitespace().any(|w| w == want))
            .collect())
    })
    .or_else(|| {
        let mut hits: Vec<&'a (String, String)> = apps.iter().copied().filter(|(d, _)| sounds_like(&want, d)).collect();
        // One app listed twice (same name) is still one app.
        hits.sort_by_key(|a| a.0.to_lowercase());
        hits.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
        one(hits)
    })
}

/// Consonants as they sound, vowels dropped: "Claude", "cloud" and "clawed"
/// are all `KLT`; "note pad" and "Notepad" are `NTPT`. Voiced and unvoiced
/// pairs fall together (b/p, d/t, g/k/c/q, v/f/ph, s/z), repeats collapse.
fn skeleton(s: &str) -> String {
    let chars: Vec<char> = s.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let sounds: &[char] = match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'h' | 'w' => &[],
            'p' if next == Some('h') => &['F'],
            'b' | 'p' => &['P'],
            'd' | 't' => &['T'],
            'c' | 'g' | 'k' | 'q' => &['K'],
            'x' => &['K', 'S'],
            'f' | 'v' => &['F'],
            's' | 'z' => &['S'],
            'j' => &['J'],
            'l' => &['L'],
            'm' => &['M'],
            'n' => &['N'],
            'r' => &['R'],
            d => {
                out.push(d);
                continue;
            }
        };
        for &k in sounds {
            if !out.ends_with(k) {
                out.push(k);
            }
        }
    }
    out
}

/// A Start menu entry that uninstalls, resets, repairs or removes something.
fn changes_something(display: &str) -> bool {
    let d = display.to_lowercase();
    [
        "uninstall",
        "reset",
        "repair",
        "remove",
        "delete",
        "clean up",
        "cleanup",
    ]
    .iter()
    .any(|w| d.contains(w))
}

/// Does `want` sound like the app `display` (its version number aside)? A
/// one-word `want` may also sound like one word of it ("cloud" -> "Claude"),
/// a longer one only like the whole name ("note pad" -> "Notepad"). Needs
/// three consonant sounds at least, so short words never match by accident.
fn sounds_like(want: &str, display: &str) -> bool {
    let w = skeleton(want);
    if w.chars().count() < 3 {
        return false;
    }
    // As in Soundex, the first letter must agree too ("account" is not
    // "Keynote"); c, k and q count as one.
    let first = |s: &str| {
        s.chars()
            .find(char::is_ascii_alphabetic)
            .map(|c| match c.to_ascii_lowercase() {
                'k' | 'q' => 'c',
                c => c,
            })
    };
    let same = |s: &str, sk: &str| sk == w && first(s) == first(want);
    let whole: String = skeleton(display).chars().filter(|c| !c.is_ascii_digit()).collect();
    same(display, &whole)
        || (!want.trim().contains(' ') && display.split_whitespace().any(|word| same(word, &skeleton(word))))
}

/// Is a process with this image path the Start menu app `parsing`?
/// A desktop app ("{FOLDERID}\notepad.exe", or a full path) by its file
/// name; a Store app ("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App") by
/// its package folder (`Microsoft.WindowsCalculator_<version>_<arch>__8wekyb3d8bbwe`).
/// Any other id (an app id like "Chrome") matches nothing: the app is then
/// found by a click instead.
pub fn image_matches(parsing: &str, image: &str) -> bool {
    let image = image.replace('/', "\\").to_lowercase();
    let parsing = parsing.trim().to_lowercase();
    if parsing.ends_with(".exe") {
        let file = |p: &str| p.rsplit('\\').next().unwrap_or_default().to_string();
        return !file(&parsing).is_empty() && file(&parsing) == file(&image);
    }
    let Some((family, _app)) = parsing.split_once('!') else {
        return false;
    };
    let Some((name, hash)) = family.rsplit_once('_') else {
        return false;
    };
    if name.is_empty() || hash.is_empty() {
        return false;
    }
    image
        .split('\\')
        .any(|dir| dir.starts_with(&format!("{name}_")) && dir.ends_with(&format!("_{hash}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opened_app_is_found_by_its_process_image() {
        let notepad = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe";
        assert!(image_matches(notepad, r"C:\Windows\System32\notepad.exe"));
        assert!(image_matches(notepad, r"C:\WINDOWS\system32\NOTEPAD.EXE"));
        assert!(!image_matches(notepad, r"C:\Program Files\Notepad++\notepad++.exe"));
        let calc = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert!(image_matches(
            calc,
            r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_11.2210.0.0_x64__8wekyb3d8bbwe\CalculatorApp.exe"
        ));
        assert!(
            !image_matches(
                calc,
                r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculatorX_1.0_x64__8wekyb3d8bbwe\a.exe"
            ),
            "another package whose name only starts the same"
        );
        assert!(!image_matches(
            calc,
            r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_1.0_x64__otherhash\a.exe"
        ));
        assert!(!image_matches(
            "Chrome",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe"
        ));
        assert!(!image_matches("", r"C:\x.exe"));
        assert!(!image_matches(".exe", r"C:\x.exe"));
    }

    #[test]
    fn links_are_http_https_or_mailto_only() {
        assert_eq!(
            link("https://example.com/a?b=1").unwrap().unwrap(),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            link("mailto:jev@example.com?subject=Hi").unwrap().unwrap(),
            "mailto:jev@example.com?subject=Hi"
        );
        assert_eq!(link("file:///C:/Windows/System32/cmd.exe"), Err(SCHEME_REFUSED));
        assert_eq!(link("ms-settings:privacy"), Err(SCHEME_REFUSED));
        assert_eq!(link("https://user:pw@example.com"), Err(INVALID_URL));
        assert_eq!(link("https://example.com/a b"), Err(INVALID_URL));
        assert_eq!(link("mailto:a@example.com?cc=x@example.com"), Err(INVALID_URL));
        assert_eq!(link("Notepad"), Ok(None));
        assert_eq!(link(r"C:\Users"), Ok(None), "a drive is not a scheme");
    }

    #[test]
    fn names_become_folders_paths_or_apps() {
        assert_eq!(
            classify("Downloads").unwrap(),
            Target::KnownFolder(KnownFolder::Downloads)
        );
        assert_eq!(classify(r"D:\Projects").unwrap(), Target::Path(r"D:\Projects".into()));
        assert_eq!(classify("notepad.exe").unwrap(), Target::App("notepad".into()));
        assert_eq!(classify(r"..\evil.exe"), Err(NOT_FOUND));
        assert_eq!(classify("javascript:alert(1)"), Err(SCHEME_REFUSED));
        assert_eq!(classify("  "), Err(NOT_FOUND));
    }

    #[test]
    fn apps_match_exact_then_a_unique_prefix_or_word() {
        let apps: Vec<(String, String)> = ["Notepad", "Calculator", "Paint", "Paint 3D", "Microsoft Edge", "Word"]
            .iter()
            .map(|n| (n.to_string(), format!("id:{n}")))
            .collect();
        assert_eq!(match_app("notepad", &apps).unwrap().0, "Notepad");
        assert_eq!(match_app("paint", &apps).unwrap().0, "Paint", "exact wins over prefix");
        assert_eq!(match_app("calc", &apps).unwrap().0, "Calculator");
        assert_eq!(match_app("edge", &apps).unwrap().0, "Microsoft Edge");
        assert!(match_app("p", &apps).is_none(), "ambiguous");
        assert!(match_app("excel", &apps).is_none());
    }

    #[test]
    fn a_misheard_name_opens_the_one_app_that_sounds_like_it() {
        let apps: Vec<(String, String)> = [
            "Claude",
            "Clock",
            "Notepad",
            "Google Chrome",
            "Excel 2013",
            "Calculator",
            "Paint",
            "Paint 3D",
            "Word 2013",
        ]
        .iter()
        .map(|n| (n.to_string(), format!("id:{n}")))
        .collect();
        let name = |w: &str| match_app(w, &apps).map(|a| a.0.as_str());
        // What speech to text made of the names, as seen in this PC's history.
        assert_eq!(name("cloud"), Some("Claude"));
        assert_eq!(name("Cloud."), Some("Claude"));
        assert_eq!(name("clawed"), Some("Claude"));
        assert_eq!(name("note pad"), Some("Notepad"));
        assert_eq!(name("crome"), Some("Google Chrome"));
        assert_eq!(name("ex cell"), Some("Excel 2013"));
        // Not close enough, or not one app: nothing opens.
        assert_eq!(name("crew"), None, "two sounds only");
        assert_eq!(name("clack"), Some("Clock"));
        assert_eq!(name("pain"), None, "Paint and Paint 3D: not one app, and too short");
        assert_eq!(name("any other"), None);
        assert_eq!(skeleton("Claude"), "KLT");
        assert_eq!(skeleton("phone"), "FN");
    }

    #[test]
    fn loose_matches_never_open_an_entry_that_changes_something() {
        let apps: Vec<(String, String)> = [
            "VLC media player - reset preferences and cache files",
            "Uninstall Node.js",
            "iSCSI Initiator",
            "Node.js",
        ]
        .iter()
        .map(|n| (n.to_string(), format!("id:{n}")))
        .collect();
        let name = |w: &str| match_app(w, &apps).map(|a| a.0.as_str());
        assert_eq!(name("files"), None, "one word of a reset entry");
        assert_eq!(
            name("node"),
            Some("Node.js"),
            "the uninstaller is never the unique prefix rival"
        );
        assert_eq!(
            name("Uninstall Node.js"),
            Some("Uninstall Node.js"),
            "only by its exact name"
        );
        assert_eq!(
            name("any other"),
            None,
            "a phrase must sound like a whole name, not one word of it"
        );
        let keynote = vec![("Keynote Editor".to_string(), "id".to_string())];
        assert_eq!(
            match_app("account", &keynote),
            None,
            "same sounds, another first letter"
        );
    }

    #[test]
    fn two_apps_that_sound_alike_open_neither() {
        let apps: Vec<(String, String)> = ["Claude", "Cloud Drive"]
            .iter()
            .map(|n| (n.to_string(), format!("id:{n}")))
            .collect();
        assert_eq!(match_app("clowd", &apps), None);
        let twice: Vec<(String, String)> = ["Claude", "Notepad", "Claude"]
            .iter()
            .map(|n| (n.to_string(), format!("id:{n}")))
            .collect();
        assert_eq!(
            match_app("cloud", &twice).unwrap().0,
            "Claude",
            "one app listed twice is one app"
        );
    }
}
