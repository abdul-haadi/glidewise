//! Open at login: a value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! Per user, no admin rights. The value starts the app hidden in the tray.

pub const VALUE_NAME: &str = "Glidewise";
pub const HIDDEN_FLAG: &str = "--background";

/// The command line stored in the Run key: the quoted exe plus the hidden flag.
pub fn command_line(exe: &std::path::Path) -> String {
    format!("\"{}\" {HIDDEN_FLAG}", exe.display())
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
        RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, w};

    const RUN: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

    fn open(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Result<HKEY, String> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, access, &mut key) }
            .ok()
            .map_err(|e| format!("Could not open the Run key: {e}"))?;
        Ok(key)
    }

    pub fn get() -> Option<String> {
        let name = HSTRING::from(super::VALUE_NAME);
        let mut buf = vec![0u16; 2048];
        let mut size = (buf.len() * 2) as u32;
        let r = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, RUN, &name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
        };
        if r.is_err() {
            return None;
        }
        let len = (size as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    pub fn set(command: &str) -> Result<(), String> {
        let key = open(KEY_SET_VALUE)?;
        let name = HSTRING::from(super::VALUE_NAME);
        let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
        let r = unsafe { RegSetValueExW(key, &name, None, REG_SZ, Some(bytes)) };
        unsafe {
            let _ = RegCloseKey(key);
        }
        r.ok().map_err(|e| format!("Could not turn on Open at login: {e}"))
    }

    pub fn remove() -> Result<(), String> {
        let key = open(KEY_SET_VALUE | KEY_QUERY_VALUE)?;
        let name = HSTRING::from(super::VALUE_NAME);
        let r = unsafe { RegDeleteValueW(key, &name) };
        unsafe {
            let _ = RegCloseKey(key);
        }
        if r.is_ok() || r == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("Could not turn off Open at login: {}", r.to_hresult().message()))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn get() -> Option<String> {
        None
    }
    pub fn set(_: &str) -> Result<(), String> {
        Err("Windows only".into())
    }
    pub fn remove() -> Result<(), String> {
        Ok(())
    }
}

/// On only when the stored command is this exe (a moved or reinstalled app
/// counts as off, and turning it on again rewrites the path).
pub fn enabled(exe: &std::path::Path) -> bool {
    imp::get().is_some_and(|v| v.eq_ignore_ascii_case(&command_line(exe)))
}

pub fn set(exe: &std::path::Path, on: bool) -> Result<(), String> {
    if on { imp::set(&command_line(exe)) } else { imp::remove() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_the_path() {
        let p = std::path::Path::new(r"C:\Program Files\Glidewise\bin\Glidewise.exe");
        assert_eq!(command_line(p), r#""C:\Program Files\Glidewise\bin\Glidewise.exe" --background"#);
    }
}
