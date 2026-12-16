//! `open` on Windows: links and folders through the shell, apps through the
//! Start menu's app list (`shell:AppsFolder`: desktop and Store apps alike).
//! The decisions are in `crate::open`.

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SHGetKnownFolderPath, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, HSTRING, w};

use crate::open::{self, KnownFolder, Target};

fn shell_open(what: &str) -> Result<(), String> {
    // SAFETY: valid wide strings for the call; no window owner.
    let r = unsafe {
        ShellExecuteW(
            Some(HWND::default()),
            w!("open"),
            &HSTRING::from(what),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute returns a value above 32 on success.
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("open: Windows could not open it (code {})", r.0 as isize))
    }
}

fn known_folder_path(k: KnownFolder) -> Option<String> {
    let id: GUID = match k {
        KnownFolder::Home => FOLDERID_Profile,
        KnownFolder::Desktop => FOLDERID_Desktop,
        KnownFolder::Documents => FOLDERID_Documents,
        KnownFolder::Downloads => FOLDERID_Downloads,
        KnownFolder::Pictures => FOLDERID_Pictures,
        KnownFolder::Music => FOLDERID_Music,
        KnownFolder::Videos => FOLDERID_Videos,
    };
    // SAFETY: the returned string is freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// The Start menu's apps: (display name, parsing name), e.g.
/// ("Notepad", "{1AC14E77-...}\notepad.exe") or ("Calculator", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App").
pub fn start_menu_apps() -> Result<Vec<(String, String)>, String> {
    // SAFETY: COM is initialized on the session thread (win::init); the
    // strings are freed with CoTaskMemFree.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("open: apps folder: {e}"))?;
        let items: IEnumShellItems = folder
            .BindToHandler(None, &BHID_EnumItems)
            .map_err(|e| format!("open: apps list: {e}"))?;
        let mut out = Vec::new();
        loop {
            let mut got = [None];
            let mut fetched = 0u32;
            if items.Next(&mut got, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = got[0].take() else { break };
            let name = |kind| {
                item.GetDisplayName(kind).ok().and_then(|p| {
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                })
            };
            if let (Some(display), Some(parsing)) = (name(SIGDN_NORMALDISPLAY), name(SIGDN_PARENTRELATIVEPARSING)) {
                out.push((display, parsing));
            }
            if out.len() > 5000 {
                break;
            }
        }
        Ok(out)
    }
}

/// Open `name`: returns `observed.via`, and for an app its Start menu
/// parsing name (to find its process afterwards, `open::image_matches`).
pub fn open(name: &str) -> Result<(&'static str, Option<String>), String> {
    match open::classify(name).map_err(str::to_string)? {
        Target::Link(url) => shell_open(&url).map(|_| ("shell-link", None)),
        Target::KnownFolder(k) => {
            let p = known_folder_path(k).ok_or(open::NOT_FOUND)?;
            shell_open(&p).map(|_| ("shell-folder", None))
        }
        Target::Path(p) => {
            // Only an existing plain folder: never a file or a program.
            if !Path::new(&p).is_dir() {
                return Err(open::NOT_FOUND.into());
            }
            shell_open(&p).map(|_| ("shell-folder", None))
        }
        Target::App(app) => {
            let apps = start_menu_apps()?;
            let (_, parsing) = open::match_app(&app, &apps).ok_or(open::NOT_FOUND)?;
            shell_open(&format!("shell:AppsFolder\\{parsing}")).map(|_| ("shell-app", Some(parsing.clone())))
        }
    }
}
