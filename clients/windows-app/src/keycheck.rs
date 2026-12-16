//! Checks a pasted API key before it is saved: one free request that lists
//! models or describes the key. No screenshot, no prompt, nothing billed.
//! Port of the macOS app's `KeyCheck`. The request goes where the brain will
//! send that key: the company's own API, or the base URL set for it in
//! `GLIDEWISE_<VENDOR>_BASE_URL`. A base URL the brain itself would refuse
//! never gets the key; the key is then saved without a check.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Valid,
    Limited,
    Refused,
    Unreachable,
    NotVerified,
}

impl Verdict {
    /// Whether to save without asking again.
    pub fn saves(self) -> bool {
        matches!(self, Verdict::Valid | Verdict::Limited | Verdict::NotVerified)
    }

    pub fn message(self) -> &'static str {
        match self {
            Verdict::Valid => "Key checked and saved in Credential Manager.",
            Verdict::Limited => "Key accepted and saved, but the company says it is over its limit or out of credit.",
            Verdict::Refused => "The company refused this key. Check it and paste it again.",
            Verdict::Unreachable => "Could not check the key (no connection?). Save it anyway, or try again.",
            Verdict::NotVerified => "Saved in Credential Manager, not verified: your custom base URL could not confirm the key.",
        }
    }
}

pub struct Route {
    pub vendor: &'static str,
    pub base: &'static str,
    pub path: &'static str,
}

pub fn route(provider: &str) -> Option<Route> {
    let r = |vendor, base, path| Some(Route { vendor, base, path });
    match provider {
        "OpenAI" => r("openai", "https://api.openai.com/v1", "/models"),
        "Anthropic" => r("anthropic", "https://api.anthropic.com/v1", "/models"),
        "Gemini" => r("gemini", "https://generativelanguage.googleapis.com/v1beta", "/models"),
        "OpenRouter" => r("openrouter", "https://openrouter.ai/api/v1", "/key"),
        "DeepSeek" => r("deepseek", "https://api.deepseek.com", "/models"),
        _ => None,
    }
}

fn headers(vendor: &str, key: &str) -> Vec<(&'static str, String)> {
    match vendor {
        "anthropic" => vec![("x-api-key", key.into()), ("anthropic-version", "2023-06-01".into())],
        "gemini" => vec![("x-goog-api-key", key.into())],
        _ => vec![("Authorization", format!("Bearer {key}"))],
    }
}

/// Would the brain send keys to this base URL? Same rule as `check_base_url`
/// in src/freefall/config.py: https, or http only to this PC.
pub fn brain_allows(base_url: &str) -> bool {
    let u = base_url.trim();
    let (scheme, rest) = match u.split_once("://") {
        Some(p) => p,
        None => return false,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h).trim_matches(['[', ']']);
    match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => {
            host.eq_ignore_ascii_case("localhost") || host == "::1" || {
                let parts: Vec<&str> = host.split('.').collect();
                parts.len() == 4 && parts[0] == "127" && parts.iter().all(|p| p.parse::<u8>().is_ok())
            }
        }
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Send { url: String, headers: Vec<(&'static str, String)>, custom: bool },
    SaveUnchecked,
    None,
}

pub fn plan(provider: &str, key: &str, base_url: Option<&str>) -> Plan {
    let k = key.trim();
    let Some(r) = route(provider) else { return Plan::None };
    if k.is_empty() {
        return Plan::None;
    }
    let custom = base_url.map(|b| b.trim().trim_end_matches('/')).unwrap_or("");
    let is_custom = !custom.is_empty() && custom != r.base;
    if is_custom && !brain_allows(custom) {
        return Plan::SaveUnchecked;
    }
    Plan::Send {
        url: format!("{}{}", if is_custom { custom } else { r.base }, r.path),
        headers: headers(r.vendor, k),
        custom: is_custom,
    }
}

/// The HTTP status of the check -> a verdict. None = no response at all.
pub fn verdict(status: Option<u16>, custom: bool) -> Verdict {
    match status {
        None => {
            if custom {
                Verdict::NotVerified
            } else {
                Verdict::Unreachable
            }
        }
        Some(200..=299) => Verdict::Valid,
        Some(401 | 403) => Verdict::Refused,
        Some(402 | 429) => Verdict::Limited,
        Some(400) if !custom => Verdict::Refused, // Gemini answers 400 API_KEY_INVALID
        Some(_) => {
            if custom {
                Verdict::NotVerified
            } else {
                Verdict::Unreachable
            }
        }
    }
}

/// The base URL the brain will use for this provider, from its environment.
pub fn env_base_url(provider: &str) -> Option<String> {
    let r = route(provider)?;
    std::env::var(format!("GLIDEWISE_{}_BASE_URL", r.vendor.to_ascii_uppercase())).ok().filter(|v| !v.trim().is_empty())
}

/// Runs the check over the network (10 s timeout).
pub fn check(provider: &str, key: &str) -> Verdict {
    match plan(provider, key, env_base_url(provider).as_deref()) {
        Plan::None => Verdict::Unreachable,
        Plan::SaveUnchecked => Verdict::NotVerified,
        Plan::Send { url, headers, custom } => {
            use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(10)))
                .http_status_as_error(false)
                // Windows' TLS and Windows' own certificate store.
                .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
                .build()
                .into();
            let mut req = agent.get(&url);
            for (h, v) in &headers {
                req = req.header(*h, v);
            }
            let status = req.call().ok().map(|r| r.status().as_u16());
            verdict(status, custom)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_map_to_verdicts() {
        assert_eq!(verdict(Some(200), false), Verdict::Valid);
        assert_eq!(verdict(Some(401), false), Verdict::Refused);
        assert_eq!(verdict(Some(429), false), Verdict::Limited);
        assert_eq!(verdict(Some(400), false), Verdict::Refused);
        assert_eq!(verdict(Some(400), true), Verdict::NotVerified);
        assert_eq!(verdict(Some(500), false), Verdict::Unreachable);
        assert_eq!(verdict(None, false), Verdict::Unreachable);
        assert_eq!(verdict(None, true), Verdict::NotVerified);
        assert!(!Verdict::Refused.saves() && !Verdict::Unreachable.saves() && Verdict::Limited.saves());
    }

    #[test]
    fn plans_use_the_right_header_and_never_leak_to_a_refused_base_url() {
        let Plan::Send { url, headers, custom } = plan("Anthropic", " sk-ant ", None) else { panic!() };
        assert_eq!(url, "https://api.anthropic.com/v1/models");
        assert_eq!(headers[0], ("x-api-key", "sk-ant".to_string()));
        assert!(!custom);
        assert_eq!(plan("OpenAI", "k", Some("http://evil.example.com/v1")), Plan::SaveUnchecked);
        let Plan::Send { url, custom, .. } = plan("OpenAI", "k", Some("http://127.0.0.1:4000/v1/")) else { panic!() };
        assert_eq!((url.as_str(), custom), ("http://127.0.0.1:4000/v1/models", true));
        assert_eq!(plan("Demo", "k", None), Plan::None);
        assert_eq!(plan("OpenAI", "  ", None), Plan::None);
    }

    #[test]
    fn brain_base_url_rule() {
        assert!(brain_allows("https://gw.example.com/v1"));
        assert!(brain_allows("http://localhost:8080"));
        assert!(!brain_allows("http://10.0.0.2/v1"));
        assert!(!brain_allows("https://user:pw@gw.example.com"));
        assert!(!brain_allows("ftp://x"));
    }
}
