//! Starting and supervising the local brain from the app.
//!
//! Port of the macOS app's `BrainLaunch` (pure logic) and `BrainProcess`
//! (the child process). Keys reach the brain only as environment variables of
//! the child (never arguments, files, logs or the WebSocket), and only for a
//! brain this app starts: a brain someone else runs never gets them. The child
//! is in a Job Object that kills it when the app goes away, and it also exits
//! on its own when its stdin closes (`GLIDEWISE_EXIT_WITH_APP=1`), so a crashed
//! app never leaves a brain with stale keys behind.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hash, Hasher};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const DEFAULT_BRAIN_URL: &str = "ws://127.0.0.1:8765/v1/session";
pub const DEFAULT_PORT: u16 = 8765;

/// A provider the app offers, with the brain's vendor prefix and key name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Provider {
    /// Shown in the UI and stored in settings.
    pub name: &'static str,
    /// Brain spec prefix.
    pub vendor: &'static str,
    /// Credential Manager account = environment variable name.
    pub key_account: Option<&'static str>,
    pub default_model: &'static str,
    /// Where to get a key, plain words.
    pub key_hint: &'static str,
}

impl Provider {
    /// Replays a fixed script without looking at the screen: dry run only.
    pub fn scripted(&self) -> bool {
        self.vendor == "fake"
    }
}

pub const PROVIDERS: &[Provider] = &[
    Provider { name: "OpenRouter", vendor: "openrouter", key_account: Some("OPENROUTER_API_KEY"),
        default_model: "google/gemini-3.1-flash-lite", key_hint: "One key for many models: openrouter.ai/keys" },
    Provider { name: "OpenAI", vendor: "openai", key_account: Some("OPENAI_API_KEY"),
        default_model: "gpt-6-luna", key_hint: "platform.openai.com/api-keys" },
    Provider { name: "Anthropic", vendor: "anthropic", key_account: Some("ANTHROPIC_API_KEY"),
        default_model: "claude-haiku-5-5", key_hint: "console.anthropic.com/settings/keys" },
    Provider { name: "Gemini", vendor: "gemini", key_account: Some("GEMINI_API_KEY"),
        default_model: "gemini-3.1-flash-lite", key_hint: "aistudio.google.com/apikey" },
    Provider { name: "DeepSeek", vendor: "deepseek", key_account: Some("DEEPSEEK_API_KEY"),
        default_model: "deepseek-flash", key_hint: "platform.deepseek.com/api_keys" },
    Provider { name: "Local", vendor: "ollama", key_account: None,
        default_model: "qwen2.5vl:7b", key_hint: "Runs on this PC with Ollama, no key needed" },
    Provider { name: "ChatGPT plan", vendor: "chatgpt", key_account: None,
        default_model: "default", key_hint: "Uses your own Codex CLI (codex login), no API key" },
    Provider { name: "Demo", vendor: "fake", key_account: None,
        default_model: "demo", key_hint: "A scripted model for a first look: no key, no network" },
];

pub fn provider(name: &str) -> &'static Provider {
    PROVIDERS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .unwrap_or(&PROVIDERS[0])
}

/// Every account the app can store (Settings > Models > API keys).
pub fn key_accounts() -> Vec<&'static str> {
    PROVIDERS.iter().filter_map(|p| p.key_account).collect()
}

/// "OpenRouter" + "google/gemini-3.1-flash-lite" -> "openrouter:google/gemini-3.1-flash-lite".
pub fn spec(provider_name: &str, model: &str) -> String {
    let p = provider(provider_name);
    let m = model.trim();
    format!("{}:{}", p.vendor, if m.is_empty() { p.default_model } else { m })
}

/// The accounts handed to the brain the app starts: the selected provider's
/// key, the Live model's key, and the OpenAI key (push-to-talk speech-to-text
/// and the safety checker; the brain falls back offline without it).
pub fn brain_key_accounts(provider_name: &str, live_provider: &str) -> Vec<&'static str> {
    let live_vendor = live_provider.split(':').next().unwrap_or("").to_ascii_lowercase();
    let live_key = match live_vendor.as_str() {
        "gemini-live" | "gemini" => Some("GEMINI_API_KEY"),
        "openai-realtime" | "realtime" | "openai" => Some("OPENAI_API_KEY"),
        _ => None,
    };
    let mut out: Vec<&'static str> = Vec::new();
    for a in [provider(provider_name).key_account, live_key, Some("OPENAI_API_KEY")].into_iter().flatten() {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// Environment for the brain the app starts: the app's own environment, plus
/// the keys, plus the key names (never values), plus the exit-with-app switch.
pub fn child_environment(base: &HashMap<String, String>, keys: &BTreeMap<String, String>) -> HashMap<String, String> {
    let mut env = base.clone();
    let given: Vec<(&String, &String)> = keys.iter().filter(|(_, v)| !v.is_empty()).collect();
    for (k, v) in &given {
        env.insert((*k).clone(), (*v).clone());
    }
    let names: Vec<&str> = given.iter().map(|(k, _)| k.as_str()).collect();
    env.insert("GLIDEWISE_APP_KEYS".into(), names.join(","));
    env.insert("GLIDEWISE_EXIT_WITH_APP".into(), "1".into());
    env.insert("PYTHONUNBUFFERED".into(), "1".into());
    // The brain then names this app's own settings ("Settings > API keys").
    env.insert("GLIDEWISE_APP_PLATFORM".into(), "windows".into());
    env
}

/// In-memory fingerprint of the keys a brain was started with, so a changed
/// key restarts it. Seeded per process; never persisted.
pub fn fingerprint(keys: &BTreeMap<String, String>) -> u64 {
    static SEED: OnceLock<std::collections::hash_map::RandomState> = OnceLock::new();
    let mut h = SEED.get_or_init(Default::default).build_hasher();
    for (k, v) in keys.iter().filter(|(_, v)| !v.is_empty()) {
        k.hash(&mut h);
        v.hash(&mut h);
    }
    h.finish()
}

/// Scrub key values and common token shapes from text shown in the UI.
pub fn redact(text: &str, secrets: &[String]) -> String {
    static PATTERNS: OnceLock<Vec<(regex::Regex, &'static str)>> = OnceLock::new();
    let mut t = text.to_string();
    for s in secrets.iter().filter(|s| s.chars().count() >= 8) {
        t = t.replace(s.as_str(), "[redacted]");
    }
    let patterns = PATTERNS.get_or_init(|| {
        [
            (r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=\-]{6,}", "$1 [redacted]"),
            (r"(?i)\bsk-[A-Za-z0-9_\-]{8,}", "[redacted]"),
            (r"\bAIza[0-9A-Za-z_\-]{30,}", "[redacted]"),
            (r#"(?i)([?&](?:key|api[_-]?key|access[_-]?token|token)=)[^&\s"']+"#, "${1}[redacted]"),
        ]
        .into_iter()
        .map(|(p, r)| (regex::Regex::new(p).expect("redaction pattern"), r))
        .collect()
    });
    for (re, rep) in patterns {
        t = re.replace_all(&t, *rep).into_owned();
    }
    t
}

/// Host and port when the brain URL points at this PC (the only case the app
/// starts a brain).
pub fn local_endpoint(url: &str) -> Option<(String, u16)> {
    let rest = url.trim().strip_prefix("ws://").or_else(|| url.trim().strip_prefix("wss://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        (h.to_string(), after.strip_prefix(':').map(str::to_string))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p.to_string())),
            None => (authority.to_string(), None),
        }
    };
    let host = host.to_ascii_lowercase();
    if !["127.0.0.1", "localhost", "::1"].contains(&host.as_str()) {
        return None;
    }
    let port = match port {
        Some(p) => p.parse::<u16>().ok().filter(|p| *p > 0)?,
        None => DEFAULT_PORT,
    };
    Some((if host == "localhost" { "127.0.0.1".into() } else { host }, port))
}

/// An absolute ws:// or wss:// URL with a host and no fragment.
pub fn valid_session_url(url: &str) -> bool {
    let u = url.trim();
    let Some(rest) = u.strip_prefix("ws://").or_else(|| u.strip_prefix("wss://")) else { return false };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    !authority.is_empty() && !u.contains('#') && !authority.ends_with(':')
}

/// Where an install recorded the brain (`%APPDATA%\Glidewise\brain.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub struct Install {
    pub python: Option<String>,
    pub root: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    /// The brain shipped with the app (the MSI build).
    pub bundled: bool,
}

/// Flags for the bundled interpreter: -I isolates it from the user's Python,
/// -B never writes bytecode into Program Files, -u keeps the log unbuffered.
pub const BUNDLED_FLAGS: [&str; 3] = ["-I", "-B", "-u"];

pub const NOT_INSTALLED: &str = "Glidewise could not find its brain. Reinstall Glidewise, or in the Glidewise folder run: \
     python -m venv .venv  then  .venv\\Scripts\\pip install -e .";

/// The MSI puts the app in `<install>\bin` and the brain in `<install>\brain\python`.
pub fn bundled_python_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![exe_dir.join("brain").join("python").join("python.exe")];
    if let Some(parent) = exe_dir.parent() {
        out.push(parent.join("brain").join("python").join("python.exe"));
    }
    out
}

/// A Glidewise checkout above the app (a dev build in `clients\windows-app\target\...`).
pub fn repo_root_above(exe_dir: &Path, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    exe_dir
        .ancestors()
        .find(|d| exists(&d.join("pyproject.toml")) && exists(&d.join("src").join("freefall")))
        .map(Path::to_path_buf)
}

/// Pick the interpreter for `python ARGS`: the brain shipped with the app,
/// then the recorded Python, then a checkout's `.venv`, then `uv run`.
pub fn python_command(
    python_args: Vec<String>,
    install: Option<&Install>,
    exe_dir: &Path,
    uv_candidates: &[PathBuf],
    exists: &dyn Fn(&Path) -> bool,
) -> Result<Command, &'static str> {
    if let Some(py) = bundled_python_candidates(exe_dir).into_iter().find(|p| exists(p)) {
        let mut arguments: Vec<String> = BUNDLED_FLAGS.iter().map(|s| s.to_string()).collect();
        arguments.extend(python_args);
        return Ok(Command { executable: py, arguments, bundled: true });
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(r) = install.and_then(|i| i.root.as_deref()) {
        roots.push(PathBuf::from(r));
    }
    if let Some(r) = repo_root_above(exe_dir, exists) {
        roots.push(r);
    }
    roots.retain(|r| exists(&r.join("pyproject.toml")));
    let mut pythons: Vec<PathBuf> = install.and_then(|i| i.python.as_deref()).map(PathBuf::from).into_iter().collect();
    pythons.extend(roots.iter().map(|r| r.join(".venv").join("Scripts").join("python.exe")));
    if let Some(py) = pythons.into_iter().find(|p| exists(p)) {
        return Ok(Command { executable: py, arguments: python_args, bundled: false });
    }
    if let (Some(root), Some(uv)) = (roots.first(), uv_candidates.iter().find(|p| exists(p))) {
        let mut arguments = vec!["run".into(), "--quiet".into(), "--project".into(), root.display().to_string(), "python".into()];
        arguments.extend(python_args);
        return Ok(Command { executable: uv.clone(), arguments, bundled: false });
    }
    Err(NOT_INSTALLED)
}

pub fn serve_arguments(host: &str, port: u16, provider_spec: &str, extra: &[String]) -> Vec<String> {
    let mut a: Vec<String> = ["-m", "freefall.cli", "serve", "--host", host, "--port"].iter().map(|s| s.to_string()).collect();
    a.push(port.to_string());
    a.push("--provider".into());
    a.push(provider_spec.into());
    a.extend(extra.iter().cloned());
    a
}

/// Turn the tail of the brain's log into one plain sentence.
pub fn explain(log_tail: &str, port: u16, bundled: bool, log_path: &Path) -> String {
    let t = log_tail;
    let missing_module = t.contains("No module named") || t.contains("ModuleNotFoundError");
    if bundled && (missing_module || t.contains("DLL load failed")) {
        return "Glidewise's built-in brain is damaged. Reinstall Glidewise.".into();
    }
    if missing_module {
        return "The brain's Python setup is incomplete. In the Glidewise folder run: .venv\\Scripts\\pip install -e .".into();
    }
    if t.contains("already in use") || t.contains("10048") || t.contains("only one usage of each socket address") {
        return format!("Port {port} is taken by another program. Quit it, or change the brain URL in Settings.");
    }
    if t.contains("must be private") {
        return "The folder .glidewise in your user folder is shared with other users. Make it private to you.".into();
    }
    if t.contains("requires a different Python") || t.contains("SyntaxError") {
        return "The brain needs Python 3.11 or newer.".into();
    }
    if let Some(last) = t.lines().map(str::trim).filter(|l| !l.is_empty()).last() {
        let short: String = last.chars().take(160).collect();
        return format!("The brain stopped: {short}");
    }
    format!("The brain did not start. See {}", log_path.display())
}

/// True when something accepts TCP connections on host:port.
pub fn listening(host: &str, port: u16) -> bool {
    let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => return false,
    };
    addrs.iter().any(|a| TcpStream::connect_timeout(a, Duration::from_millis(300)).is_ok())
}

/// What the app shows about the brain.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", content = "detail", rename_all = "snake_case")]
pub enum Status {
    Stopped,
    Starting,
    /// The brain this app started.
    Running,
    /// A brain someone else started (or a remote one): used as is, no keys pushed.
    External(String),
    Failed(String),
}

/// What a start or check asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub brain_url: String,
    pub provider_spec: String,
    pub extra_arguments: Vec<String>,
    pub auto_start: bool,
}

/// Plain words when the app talks to a brain it did not start.
pub fn external_note(brain_url: &str, provider_name: &str, key_saved: bool) -> String {
    let p = provider(provider_name);
    let mut note = format!("Using the brain already running at {brain_url}.");
    if let (Some(account), true) = (p.key_account, key_saved) {
        note += &format!(
            " Your {} key is saved in Glidewise, but this brain was started outside the app and uses its own environment ({account}).",
            p.name
        );
    }
    note
}

/// The child process and what it was started with.
pub struct Supervisor {
    child: Option<std::process::Child>,
    stdin: Option<std::process::ChildStdin>,
    #[cfg(windows)]
    job: Option<job::Job>,
    spec: Option<String>,
    args: Vec<String>,
    keys_print: Option<u64>,
    pub log_path: PathBuf,
    pub start_timeout: Duration,
}

impl Supervisor {
    pub fn new(log_path: PathBuf) -> Self {
        Self {
            child: None,
            stdin: None,
            #[cfg(windows)]
            job: None,
            spec: None,
            args: Vec::new(),
            keys_print: None,
            log_path,
            start_timeout: Duration::from_secs(25),
        }
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.as_mut().map(|c| c.try_wait()), Some(Ok(None)))
    }

    /// Make sure a brain answers at `want.brain_url`. Starts one when the URL
    /// is local, auto-start is on and nothing listens; restarts our own child
    /// when the spec, the arguments or a key changed. `keys` is called only for
    /// a brain this supervisor starts or already owns.
    pub fn ensure(&mut self, want: &Want, keys: &dyn Fn() -> BTreeMap<String, String>, cmd: &dyn Fn(Vec<String>) -> Result<Command, &'static str>) -> Status {
        let Some((host, port)) = local_endpoint(&want.brain_url) else {
            return Status::External(format!("Using the remote brain at {}.", want.brain_url));
        };
        let mut current = None;
        if self.running() {
            let k = keys();
            if self.spec.as_deref() != Some(&want.provider_spec)
                || self.args != want.extra_arguments
                || self.keys_print != Some(fingerprint(&k))
            {
                self.stop();
            }
            current = Some(k);
        }
        if listening(&host, port) {
            return if self.running() { Status::Running } else { Status::External(String::new()) };
        }
        if !want.auto_start {
            return Status::Failed(format!(
                "No brain answers at {}. Start it, or turn on \"Start the brain automatically\" in Settings.",
                want.brain_url
            ));
        }
        let keys = current.unwrap_or_else(keys);
        self.start(&host, port, want, keys, cmd)
    }

    fn start(&mut self, host: &str, port: u16, want: &Want, keys: BTreeMap<String, String>, cmd: &dyn Fn(Vec<String>) -> Result<Command, &'static str>) -> Status {
        let command = match cmd(serve_arguments(host, port, &want.provider_spec, &want.extra_arguments)) {
            Ok(c) => c,
            Err(e) => return Status::Failed(e.into()),
        };
        if let Some(dir) = self.log_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let log = match std::fs::File::create(&self.log_path) {
            Ok(f) => f,
            Err(e) => return Status::Failed(format!("Could not write the brain log {}: {e}", self.log_path.display())),
        };
        let log_err = match log.try_clone() {
            Ok(f) => f,
            Err(e) => return Status::Failed(format!("Could not write the brain log: {e}")),
        };
        let base: HashMap<String, String> = std::env::vars().collect();
        let env = child_environment(&base, &keys);
        let mut c = std::process::Command::new(&command.executable);
        c.args(&command.arguments)
            .env_clear()
            .envs(&env)
            .stdin(std::process::Stdio::piped())
            .stdout(log)
            .stderr(log_err);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => return Status::Failed(format!("Could not start the brain ({}): {e}", command.executable.display())),
        };
        #[cfg(windows)]
        {
            self.job = job::Job::kill_on_close().ok().filter(|j| j.assign(&child).is_ok());
        }
        self.stdin = child.stdin.take();
        self.child = Some(child);
        self.spec = Some(want.provider_spec.clone());
        self.args = want.extra_arguments.clone();
        self.keys_print = Some(fingerprint(&keys));
        let deadline = Instant::now() + self.start_timeout;
        while Instant::now() < deadline {
            if listening(host, port) {
                return Status::Running;
            }
            if !self.running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let secrets: Vec<String> = keys.values().cloned().collect();
        let tail = redact(&self.log_tail(4000), &secrets);
        self.stop();
        Status::Failed(explain(&tail, port, command.bundled, &self.log_path))
    }

    pub fn log_tail(&self, bytes: usize) -> String {
        let Ok(d) = std::fs::read(&self.log_path) else { return String::new() };
        let start = d.len().saturating_sub(bytes);
        String::from_utf8_lossy(&d[start..]).into_owned()
    }

    /// Stop the brain this supervisor started (no-op for anyone else's).
    /// Closing stdin lets the brain exit on its own; after 3 s it is killed.
    pub fn stop(&mut self) {
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            let deadline = Instant::now() + Duration::from_secs(3);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        #[cfg(windows)]
        {
            self.job = None;
        }
        self.spec = None;
        self.args.clear();
        self.keys_print = None;
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    /// A Job Object that kills its processes when its last handle closes (the
    /// app exits or crashes).
    pub struct Job(HANDLE);

    // The handle is only used to assign and to close.
    unsafe impl Send for Job {}

    impl Job {
        pub fn kill_on_close() -> windows::core::Result<Self> {
            unsafe {
                let h = CreateJobObjectW(None, None)?;
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )?;
                Ok(Job(h))
            }
        }

        pub fn assign(&self, child: &std::process::Child) -> windows::core::Result<()> {
            unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())) }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_uses_the_default_model_when_blank() {
        assert_eq!(spec("OpenRouter", " "), "openrouter:google/gemini-3.1-flash-lite");
        assert_eq!(spec("anthropic", "claude-opus-5-5"), "anthropic:claude-opus-5-5");
        assert_eq!(spec("nope", ""), "openrouter:google/gemini-3.1-flash-lite");
    }

    #[test]
    fn brain_gets_provider_live_and_openai_keys_once() {
        assert_eq!(brain_key_accounts("Anthropic", "gemini-live:x"), ["ANTHROPIC_API_KEY", "GEMINI_API_KEY", "OPENAI_API_KEY"]);
        assert_eq!(brain_key_accounts("OpenAI", "openai-realtime:x"), ["OPENAI_API_KEY"]);
        assert_eq!(brain_key_accounts("Demo", "bogus:x"), ["OPENAI_API_KEY"]);
    }

    #[test]
    fn child_environment_names_keys_but_skips_empty_ones() {
        let base = HashMap::from([("PATH".to_string(), "x".to_string())]);
        let keys = BTreeMap::from([("A_KEY".to_string(), "v".to_string()), ("B_KEY".to_string(), String::new())]);
        let env = child_environment(&base, &keys);
        assert_eq!(env["A_KEY"], "v");
        assert!(!env.contains_key("B_KEY"));
        assert_eq!(env["GLIDEWISE_APP_KEYS"], "A_KEY");
        assert_eq!(env["GLIDEWISE_EXIT_WITH_APP"], "1");
        assert_eq!(env["GLIDEWISE_APP_PLATFORM"], "windows");
        assert_eq!(env["PATH"], "x");
    }

    #[test]
    fn fingerprint_changes_with_a_key() {
        let a = BTreeMap::from([("K".to_string(), "one".to_string())]);
        let b = BTreeMap::from([("K".to_string(), "two".to_string())]);
        assert_ne!(fingerprint(&a), fingerprint(&b));
        assert_eq!(fingerprint(&a), fingerprint(&a.clone()));
    }

    #[test]
    fn redact_scrubs_secrets_and_token_shapes() {
        let s = "key mysecretvalue Bearer abcdefgh sk-abcdefghijk url?api_key=zzz&x=1";
        let r = redact(s, &["mysecretvalue".into()]);
        assert!(!r.contains("mysecretvalue"));
        assert!(r.contains("Bearer [redacted]"));
        assert!(!r.contains("sk-abcdefghijk"));
        assert!(r.contains("api_key=[redacted]&x=1"), "{r}");
    }

    #[test]
    fn only_loopback_urls_are_local() {
        assert_eq!(local_endpoint(DEFAULT_BRAIN_URL), Some(("127.0.0.1".into(), 8765)));
        assert_eq!(local_endpoint("ws://localhost/v1/session"), Some(("127.0.0.1".into(), 8765)));
        assert_eq!(local_endpoint("ws://[::1]:9000/v1"), Some(("::1".into(), 9000)));
        assert_eq!(local_endpoint("ws://example.com:8765/v1"), None);
        assert_eq!(local_endpoint("http://127.0.0.1:8765"), None);
        assert_eq!(local_endpoint("ws://127.0.0.1:0/"), None);
    }

    #[test]
    fn session_urls_need_ws_and_a_host() {
        assert!(valid_session_url(DEFAULT_BRAIN_URL));
        assert!(!valid_session_url("http://127.0.0.1:8765"));
        assert!(!valid_session_url("ws:///v1"));
        assert!(!valid_session_url("ws://h/v1#frag"));
    }

    #[test]
    fn interpreter_search_order() {
        let exe_dir = Path::new(r"C:\Program Files\Glidewise\bin");
        let bundled = PathBuf::from(r"C:\Program Files\Glidewise\brain\python\python.exe");
        let b = bundled.clone();
        let c = python_command(vec!["-m".into()], None, exe_dir, &[], &move |p| p == b).unwrap();
        assert!(c.bundled);
        assert_eq!(c.executable, bundled);
        assert_eq!(c.arguments, ["-I", "-B", "-u", "-m"]);

        let dev = Path::new(r"D:\ff\clients\windows-app\target\debug");
        let venv = PathBuf::from(r"D:\ff\.venv\Scripts\python.exe");
        let present = [PathBuf::from(r"D:\ff\pyproject.toml"), PathBuf::from(r"D:\ff\src\freefall"), venv.clone()];
        let c = python_command(vec![], None, dev, &[], &move |p| present.iter().any(|x| x == p)).unwrap();
        assert_eq!(c.executable, venv);
        assert!(!c.bundled);

        let uv = PathBuf::from(r"C:\uv.exe");
        let present = [PathBuf::from(r"D:\ff\pyproject.toml"), PathBuf::from(r"D:\ff\src\freefall"), uv.clone()];
        let c = python_command(vec!["x".into()], None, dev, &[uv.clone()], &move |p| present.iter().any(|x| x == p)).unwrap();
        assert_eq!(c.executable, uv);
        assert_eq!(c.arguments.last().unwrap(), "x");

        assert_eq!(python_command(vec![], None, dev, &[], &|_| false), Err(NOT_INSTALLED));
    }

    #[test]
    fn explain_names_the_common_failures() {
        let log = Path::new("brain.log");
        assert!(explain("OSError: [WinError 10048] only one usage", 8765, false, log).contains("Port 8765"));
        assert!(explain("ModuleNotFoundError: x", 1, true, log).contains("Reinstall"));
        assert!(explain("ModuleNotFoundError: x", 1, false, log).contains("pip install"));
        assert_eq!(explain("a\nboom\n\n", 1, false, log), "The brain stopped: boom");
        assert!(explain("", 1, false, log).contains("brain.log"));
    }

    #[test]
    fn external_note_mentions_the_saved_key() {
        assert!(external_note(DEFAULT_BRAIN_URL, "OpenAI", true).contains("OPENAI_API_KEY"));
        assert!(!external_note(DEFAULT_BRAIN_URL, "Demo", true).contains("key"));
    }
}
