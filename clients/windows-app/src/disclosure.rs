//! What Glidewise tells people about the data it sends, and to whom.
//! Port of the macOS app's `Disclosure` (GlidewiseCore/Disclosure.swift), with
//! "this PC" for "this Mac". Pure, so the wording is tested.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::brain;

/// The company that receives data for a brain vendor prefix; None when nothing
/// leaves the PC (a local model, the scripted Demo).
pub fn company(vendor: &str) -> Option<&'static str> {
    Some(match vendor.to_ascii_lowercase().as_str() {
        "openrouter" => "OpenRouter",
        "openai" | "openai-realtime" | "realtime" | "chatgpt" | "codex" => "OpenAI",
        "anthropic" => "Anthropic",
        "gemini" | "gemini-live" | "gemini-computer-use" => "Google",
        "deepseek" => "DeepSeek",
        "dashscope" | "qwen" | "qwen-omni" => "Alibaba Cloud",
        _ => return None,
    })
}

/// The company behind a routed model id (`google/gemini-3.1-flash-lite` -> Google).
pub fn model_company(model: &str) -> Option<&'static str> {
    let (prefix, _) = model.split_once('/')?;
    Some(match prefix.to_ascii_lowercase().as_str() {
        "google" => "Google",
        "openai" => "OpenAI",
        "anthropic" => "Anthropic",
        "meta-llama" | "meta" => "Meta",
        "mistralai" | "mistral" => "Mistral",
        "qwen" => "Alibaba Cloud",
        "x-ai" | "xai" => "xAI",
        "deepseek" => "DeepSeek",
        "moonshotai" => "Moonshot AI",
        "z-ai" => "Zhipu AI",
        "amazon" => "Amazon",
        "microsoft" => "Microsoft",
        "cohere" => "Cohere",
        _ => return None,
    })
}

/// "OpenAI", or for a router that passes the request on, "OpenRouter (Google model)".
pub fn planner_name(provider: &str, model: &str) -> Option<String> {
    let c = company(brain::provider(provider).vendor)?;
    match model_company(model) {
        Some(routed) if routed != c => Some(format!("{c} ({routed} model)")),
        _ => Some(c.to_string()),
    }
}

/// Who receives data while Glidewise runs: the planner's company, the Live
/// model's (only while Live is on), and OpenAI when its key is saved
/// (push-to-talk speech-to-text and the safety check).
pub fn recipients(provider: &str, model: &str, live_provider: Option<&str>, openai_key: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |n: Option<String>| {
        if let Some(n) = n
            && !out.contains(&n)
        {
            out.push(n);
        }
    };
    add(planner_name(provider, model));
    if let Some(live) = live_provider {
        add(company(live.split(':').next().unwrap_or("")).map(str::to_string));
    }
    if openai_key {
        add(Some("OpenAI".into()));
    }
    out
}

/// "OpenAI", "OpenAI and Google", "OpenRouter, Google and OpenAI".
pub fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The screen shown once before any frame is sent.
pub fn first_run(recipients: &[String]) -> String {
    if recipients.is_empty() {
        return "Glidewise reads your screen and the text of the app you are using on this PC only, while it is running."
            .into();
    }
    format!(
        "Glidewise sends your screen, your voice and the text of the app you are using to {}, while it is running.",
        list(recipients)
    )
}

/// The short line in the tray tooltip and popover header: "Screen → OpenAI".
pub fn short(recipients: &[String]) -> String {
    if recipients.is_empty() { "Screen stays on this PC".into() } else { format!("Screen → {}", list(recipients)) }
}

/// What the user agreed to: the companies named in the disclosure they
/// accepted (None before the first acceptance). Nothing goes to a company
/// until the user accepts a disclosure that names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    pub accepted: Option<BTreeSet<String>>,
}

impl Consent {
    pub fn unaccepted(&self, recipients: &[String]) -> Vec<String> {
        recipients
            .iter()
            .filter(|r| !self.accepted.as_ref().is_some_and(|a| a.contains(*r)))
            .cloned()
            .collect()
    }

    /// Accepted once and covers everyone. An empty list (everything stays on
    /// this PC) still needs the first acceptance.
    pub fn covers(&self, recipients: &[String]) -> bool {
        self.accepted.is_some() && self.unaccepted(recipients).is_empty()
    }

    pub fn accept(&mut self, recipients: &[String]) {
        self.accepted.get_or_insert_with(BTreeSet::new).extend(recipients.iter().cloned());
    }
}

/// What Insert types: one line (never presses Return, which sends in chat
/// apps), whitespace collapsed, control and format characters removed, at most
/// 2,000 characters (MAX_TYPE_CHARS in commands.py). Copy keeps the exact text.
pub fn for_insert(text: &str) -> Option<String> {
    let t: Vec<String> = text
        .split_whitespace()
        .map(|w| w.chars().filter(|c| !c.is_control() && !is_format(*c)).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect();
    let t = t.join(" ");
    if t.is_empty() { None } else { Some(t.chars().take(2000).collect()) }
}

/// Unicode format characters (Cf): bidi overrides, zero-width marks.
fn is_format(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routed_models_name_both_companies() {
        assert_eq!(planner_name("OpenRouter", "google/gemini-3.1-flash-lite").unwrap(), "OpenRouter (Google model)");
        assert_eq!(planner_name("OpenAI", "gpt-6-luna").unwrap(), "OpenAI");
        assert_eq!(planner_name("Demo", "demo"), None);
        assert_eq!(planner_name("Local", "qwen2.5vl:7b"), None);
    }

    #[test]
    fn recipients_add_live_and_openai_once() {
        let r = recipients("Anthropic", "claude-haiku-5-5", Some("gemini-live:x"), true);
        assert_eq!(r, ["Anthropic", "Google", "OpenAI"]);
        assert_eq!(recipients("OpenAI", "x", None, true), ["OpenAI"]);
        assert!(recipients("Demo", "demo", None, false).is_empty());
        assert_eq!(list(&r), "Anthropic, Google and OpenAI");
    }

    #[test]
    fn consent_asks_again_for_a_new_company() {
        let mut c = Consent::default();
        assert!(!c.covers(&[]), "the first acceptance is needed even when nothing leaves");
        c.accept(&["OpenAI".into()]);
        assert!(c.covers(&["OpenAI".into()]));
        assert_eq!(c.unaccepted(&["OpenAI".into(), "Google".into()]), ["Google"]);
    }

    #[test]
    fn insert_is_one_clean_line() {
        assert_eq!(for_insert("  hello\n\nworld\u{202E}! ").unwrap(), "hello world!");
        assert_eq!(for_insert(" \n\t"), None);
        assert_eq!(for_insert(&"x".repeat(3000)).unwrap().len(), 2000);
    }

    #[test]
    fn first_run_wording() {
        assert!(first_run(&[]).contains("on this PC only"));
        assert!(first_run(&["OpenAI".into()]).contains("to OpenAI, while"));
        assert_eq!(short(&["OpenAI".into()]), "Screen → OpenAI");
    }
}
