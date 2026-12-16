//! API keys in Windows Credential Manager (the Keychain's counterpart).
//! One generic credential per key, target `ai.glidewise.app/<ENV NAME>`,
//! persisted for this user on this PC only (`CRED_PERSIST_LOCAL_MACHINE`).
//! Values never go to files, logs, arguments or the WebSocket.

pub const TARGET_PREFIX: &str = "ai.glidewise.app/";

pub fn target(account: &str) -> String {
    format!("{TARGET_PREFIX}{account}")
}

/// Only the names the app knows may be stored or read.
pub fn allowed(account: &str) -> bool {
    crate::brain::key_accounts().contains(&account)
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
    use windows::Win32::Security::Credentials::{
        CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
        CredWriteW,
    };
    use windows::core::{HSTRING, PWSTR};

    pub fn write(account: &str, secret: &str) -> Result<(), String> {
        let target = HSTRING::from(super::target(account));
        let user = HSTRING::from(account);
        let mut blob = secret.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr() as *mut u16),
            Comment: PWSTR::null(),
            LastWritten: FILETIME::default(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR(user.as_ptr() as *mut u16),
        };
        let r = unsafe { CredWriteW(&cred, 0) };
        blob.iter_mut().for_each(|b| *b = 0);
        r.map_err(|e| format!("Could not save the key in Credential Manager: {e}"))
    }

    pub fn read(account: &str) -> Option<String> {
        let target = HSTRING::from(super::target(account));
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            CredReadW(&target, CRED_TYPE_GENERIC, None, &mut p).ok()?;
            let c = &*p;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let s = String::from_utf8(bytes.to_vec()).ok();
            CredFree(p as *const core::ffi::c_void);
            s
        }
    }

    pub fn delete(account: &str) -> Result<(), String> {
        let target = HSTRING::from(super::target(account));
        match unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
            Err(e) => Err(format!("Could not remove the key: {e}")),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn write(_: &str, _: &str) -> Result<(), String> {
        Err("Credential Manager is Windows only".into())
    }
    pub fn read(_: &str) -> Option<String> {
        None
    }
    pub fn delete(_: &str) -> Result<(), String> {
        Ok(())
    }
}

pub fn write(account: &str, secret: &str) -> Result<(), String> {
    if !allowed(account) {
        return Err(format!("{account} is not a key Glidewise uses"));
    }
    let s = secret.trim();
    if s.is_empty() {
        return delete(account);
    }
    imp::write(account, s)
}

pub fn read(account: &str) -> Option<String> {
    if !allowed(account) {
        return None;
    }
    imp::read(account).filter(|s| !s.is_empty())
}

pub fn delete(account: &str) -> Result<(), String> {
    if !allowed(account) {
        return Err(format!("{account} is not a key Glidewise uses"));
    }
    imp::delete(account)
}

pub fn saved(account: &str) -> bool {
    read(account).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_accounts() {
        assert!(allowed("OPENAI_API_KEY"));
        assert!(!allowed("PATH"));
        assert!(write("PATH", "x").is_err());
        assert_eq!(read("PATH"), None);
        assert_eq!(target("OPENAI_API_KEY"), "ai.glidewise.app/OPENAI_API_KEY");
    }

    /// Writes a real credential; runs on Windows only and cleans up.
    #[cfg(windows)]
    #[test]
    fn round_trip_in_credential_manager() {
        let acct = "DEEPSEEK_API_KEY";
        let before = read(acct);
        write(acct, "test-value-123").unwrap();
        assert_eq!(read(acct).as_deref(), Some("test-value-123"));
        delete(acct).unwrap();
        assert_eq!(read(acct), None);
        if let Some(v) = before {
            write(acct, &v).unwrap();
        }
    }
}
