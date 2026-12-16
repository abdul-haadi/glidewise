//! Updates on Windows (M8). The brain's `freefall update check|download`
//! finds a newer release, verifies its signed manifest (Ed25519, key shipped
//! in this build) and the installer's SHA-256 (src/freefall/update.py). The
//! app then checks the MSI's Authenticode publisher when the manifest names
//! one, runs it (a major upgrade, which restarts Glidewise), and keeps the
//! installer of the running version so a rollback is possible.
//!
//! Nothing here runs on its own: the user asks ("Check for updates"), or turns
//! on the daily check.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const PLATFORM: &str = "windows-x64";

/// What `update check|download --json` printed (the fields the app uses).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// available | up_to_date | no_key | no_build | downloaded | error
    pub status: String,
    pub current: Option<String>,
    pub version: Option<String>,
    pub message: Option<String>,
    pub error: Option<String>,
    pub notes_url: Option<String>,
    pub releases_url: Option<String>,
    pub path: Option<String>,
    pub asset: Option<Asset>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub publisher: Option<String>,
}

/// The last JSON line of the tool's output (warnings before it are skipped).
pub fn parse(stdout: &str) -> Option<Answer> {
    stdout.lines().rev().find(|l| l.trim_start().starts_with('{')).and_then(|l| serde_json::from_str(l).ok())
}

/// A web page the app may open from an answer: GitHub over https only.
pub fn safe_page(url: &str) -> bool {
    url.starts_with("https://github.com/") && !url.contains(char::is_whitespace) && url.len() < 300
}

/// `<LOCALAPPDATA>\Glidewise\Updates`: downloads, and the installers kept for rollback.
pub fn dir() -> PathBuf {
    crate::settings::local_dir().join("Updates")
}

/// The installer kept for a version (`Glidewise-<v>-x64.msi`), if any.
pub fn kept(version: &str) -> Option<PathBuf> {
    let ok = !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    let p = dir().join(format!("Glidewise-{version}-x64.msi"));
    (ok && p.is_file()).then_some(p)
}

/// Every kept installer's version, newest first.
pub fn kept_versions() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir())
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    n.strip_prefix("Glidewise-")?.strip_suffix("-x64.msi").map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|s| std::cmp::Reverse(version_key(s)));
    v
}

pub fn version_key(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// The newest kept version older than `current`: what Roll back installs.
pub fn rollback_target(current: &str, kept: &[String]) -> Option<String> {
    let cur = version_key(current);
    kept.iter().filter(|v| version_key(v) < cur).max_by_key(|v| version_key(v)).cloned()
}

/// Authenticode: the MSI must be validly signed by `publisher` (the
/// certificate subject's CN). Uses PowerShell's Get-AuthenticodeSignature
/// (WinVerifyTrust underneath), no network.
pub fn signed_by(msi: &Path, publisher: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let script = "$s = Get-AuthenticodeSignature -LiteralPath $env:FF_MSI; \"$($s.Status)|$($s.SignerCertificate.Subject)\"";
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("FF_MSI", msi)
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("Could not check the installer's signature: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let (status, subject) = text.split_once('|').unwrap_or((text.as_str(), ""));
        if status != "Valid" {
            return Err(format!("The installer is not validly signed ({status}), so it was not run."));
        }
        if !subject_names(subject, publisher) {
            return Err(format!("The installer is signed by someone else ({subject}), so it was not run."));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (msi, publisher);
        Err("Windows only".into())
    }
}

/// Does a certificate subject ("CN=Glidewise, O=..., C=...") name `publisher` as its CN?
pub fn subject_names(subject: &str, publisher: &str) -> bool {
    subject.split(',').map(str::trim).any(|p| p.strip_prefix("CN=").is_some_and(|cn| cn.trim_matches('"') == publisher))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_parse_from_the_last_json_line() {
        let a = parse("warning: x\n{\"status\":\"available\",\"version\":\"0.3.0\",\"asset\":{\"name\":\"F.msi\",\"size\":3,\"sha256\":\"ab\",\"publisher\":null}}\n").unwrap();
        assert_eq!((a.status.as_str(), a.version.as_deref()), ("available", Some("0.3.0")));
        assert_eq!(a.asset.unwrap().publisher, None);
        assert!(parse("nothing").is_none());
    }

    #[test]
    fn only_github_pages_open() {
        assert!(safe_page("https://github.com/abdul-haadi/glidewise/releases"));
        assert!(!safe_page("http://github.com/x"));
        assert!(!safe_page("https://evil.example/github.com/"));
    }

    #[test]
    fn rollback_goes_to_the_newest_older_kept_version() {
        let kept = vec!["0.2.0".to_string(), "0.3.0".into(), "0.2.5".into(), "0.4.0".into()];
        assert_eq!(rollback_target("0.3.0", &kept).as_deref(), Some("0.2.5"));
        assert_eq!(rollback_target("0.2.0", &kept), None);
        assert!(version_key("0.10.0") > version_key("0.9.9"));
    }

    #[test]
    fn publisher_is_the_certificate_cn() {
        assert!(subject_names("CN=Glidewise, O=Glidewise, C=US", "Glidewise"));
        assert!(subject_names("CN=\"Glidewise\", O=x", "Glidewise"));
        assert!(!subject_names("CN=Glidewise Evil, O=Glidewise", "Glidewise"));
        assert!(!subject_names("O=Glidewise", "Glidewise"));
    }
}
