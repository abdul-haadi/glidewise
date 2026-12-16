//! A small local memory of the user's recent tasks and stated preferences.
//! Port of the macOS app's `MemoryStore` (GlidewiseCore/Memory.swift).
//!
//! Stored only in `%USERPROFILE%\.glidewise\memory.json` (the brain's data
//! folder, as on macOS). It leaves the PC only inside the planner prompt sent
//! to the model the user chose (`memory.set`). Viewable and clearable in
//! Settings > Privacy. Only tasks the user started are kept; anything that
//! looks like a key or password is dropped.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_TASKS: usize = 12;
pub const MAX_PREFERENCES: usize = 12;
pub const MAX_ENTRY_CHARS: usize = 200;
pub const MAX_CONTEXT_CHARS: usize = 1500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub text: String,
    /// Seconds since 1970.
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub version: u32,
    pub tasks: Vec<Entry>,
    pub preferences: Vec<Entry>,
}

impl Contents {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.preferences.is_empty()
    }
}

pub fn default_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(".glidewise")
}

pub struct Store {
    pub path: PathBuf,
    pub contents: Contents,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Store {
    pub fn open(dir: &Path) -> Store {
        let path = dir.join("memory.json");
        let contents = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Store { path, contents }
    }

    /// Record a task the user asked for, plus the preference it states, if any.
    pub fn record(&mut self, task: &str) {
        let Some(t) = clean(task) else { return };
        let at = now();
        let c = &mut self.contents;
        c.version = 1;
        c.tasks.retain(|e| !e.text.eq_ignore_ascii_case(&t));
        c.tasks.insert(0, Entry { text: t, at });
        c.tasks.truncate(MAX_TASKS);
        if let Some(p) = stated_preference(task).and_then(|p| clean(&p)) {
            c.preferences.retain(|e| !e.text.eq_ignore_ascii_case(&p));
            c.preferences.insert(0, Entry { text: p, at });
            c.preferences.truncate(MAX_PREFERENCES);
        }
        let _ = self.save();
    }

    pub fn clear(&mut self) -> std::io::Result<()> {
        self.contents = Contents::default();
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The user profile folder is private to the user on Windows; write via a
    /// temp file so a crash never leaves half a file.
    pub fn save(&self) -> std::io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.contents).expect("memory serializes"))?;
        std::fs::rename(&tmp, &self.path)
    }

    pub fn context(&self) -> String {
        context(&self.contents)
    }
}

/// The short context the planner gets ("" when empty).
pub fn context(c: &Contents) -> String {
    if c.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    if !c.preferences.is_empty() {
        lines.push(format!("Stated preferences: {}", c.preferences.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join(" | ")));
    }
    if !c.tasks.is_empty() {
        lines.push(format!("Recent tasks (newest first): {}", c.tasks.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join(" | ")));
    }
    lines.join("\n").chars().take(MAX_CONTEXT_CHARS).collect()
}

/// "Remember that I use Edge", "I prefer dark mode", "always reply in French".
pub fn stated_preference(text: &str) -> Option<String> {
    let t = text.trim();
    let lower = t.to_lowercase();
    for p in ["remember that ", "remember: ", "remember "] {
        if lower.starts_with(p) {
            return Some(t[p.len()..].to_string());
        }
    }
    let starts = ["i prefer ", "i always ", "i never ", "i like ", "i use ", "call me ", "always ", "never ", "my name is "];
    starts.iter().any(|p| lower.starts_with(p)).then(|| t.to_string())
}

/// One line, capped, with anything that looks like a key or password dropped.
pub fn clean(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if ["password", "passcode", "api key", "secret", "token"].iter().any(|w| lower.contains(w)) {
        return None;
    }
    let t = text.split_whitespace().filter(|w| !looks_secret(w)).collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.chars().take(MAX_ENTRY_CHARS).collect())
}

pub fn looks_secret(w: &str) -> bool {
    let core = w.trim_matches(|c: char| c.is_ascii_punctuation());
    core.chars().count() >= 20
        && core.chars().all(|c| c.is_alphanumeric() || "-_./+=".contains(c))
        && core.chars().any(|c| c.is_ascii_digit())
        && core.chars().any(|c| c.is_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_are_recognized() {
        assert_eq!(stated_preference("Remember that I use Edge").unwrap(), "I use Edge");
        assert_eq!(stated_preference("I prefer dark mode").unwrap(), "I prefer dark mode");
        assert_eq!(stated_preference("open mail"), None);
    }

    #[test]
    fn secrets_never_get_in() {
        assert_eq!(clean("my password is hunter2"), None);
        assert_eq!(clean("use key sk1234567890abcdefghijk please").unwrap(), "use key please");
        assert_eq!(clean("   "), None);
        assert_eq!(clean(&"x ".repeat(300)).unwrap().chars().count(), MAX_ENTRY_CHARS);
    }

    #[test]
    fn record_dedupes_caps_and_builds_the_context() {
        let dir = std::env::temp_dir().join(format!("ff-mem-{}", std::process::id()));
        let mut s = Store::open(&dir);
        s.record("open mail");
        s.record("Remember that I use Edge");
        s.record("OPEN MAIL");
        assert_eq!(s.contents.tasks.len(), 2);
        assert_eq!(s.contents.tasks[0].text, "OPEN MAIL");
        let ctx = s.context();
        assert!(ctx.starts_with("Stated preferences: I use Edge"), "{ctx}");
        assert!(ctx.contains("Recent tasks (newest first): OPEN MAIL | Remember that I use Edge"));
        for i in 0..20 {
            s.record(&format!("task {i}"));
        }
        assert_eq!(s.contents.tasks.len(), MAX_TASKS);
        assert_eq!(Store::open(&dir).contents, s.contents, "saved");
        s.clear().unwrap();
        assert!(Store::open(&dir).contents.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
