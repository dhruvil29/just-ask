//! Hardware Interrupt Guard (Subsystem D5) & Policy/Secret Hygiene (Subsystem D6).
//! - Double-Esc within 1,000 ms halts everything and releases held modifiers.
//! - Physical mouse/keyboard input always outranks agent input.
//! - Untrusted repo configs (`just-ask.toml` in a cloned folder) can NEVER loosen safety.
//! - All typed text and API keys are scrubbed before hitting logs or disk.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptEvent {
    None,
    PausedByUserInput,
    KilledByDoubleEsc,
    KilledByVoiceStop,
}

pub struct HardwareInterruptGuard {
    last_esc_ms: Option<u64>,
    pub paused: bool,
    pub killed: bool,
    pub held_keys_released: bool,
}

impl Default for HardwareInterruptGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareInterruptGuard {
    pub fn new() -> Self {
        Self {
            last_esc_ms: None,
            paused: false,
            killed: false,
            held_keys_released: false,
        }
    }

    pub fn on_escape_press(&mut self, now_ms: u64) -> InterruptEvent {
        if let Some(prev) = self.last_esc_ms {
            if now_ms.saturating_sub(prev) <= 1_000 {
                self.killed = true;
                self.held_keys_released = true;
                self.last_esc_ms = None;
                return InterruptEvent::KilledByDoubleEsc;
            }
        }
        self.last_esc_ms = Some(now_ms);
        InterruptEvent::None
    }

    pub fn on_physical_user_input(&mut self) -> InterruptEvent {
        self.paused = true;
        self.held_keys_released = true;
        InterruptEvent::PausedByUserInput
    }

    pub fn on_voice_kill_word(&mut self) -> InterruptEvent {
        self.killed = true;
        self.held_keys_released = true;
        InterruptEvent::KilledByVoiceStop
    }

    pub fn reset(&mut self) {
        self.last_esc_ms = None;
        self.paused = false;
        self.killed = false;
        self.held_keys_released = false;
    }
}

/// Scrubs typed text to `[typed N chars: kind]` so passwords/cards/private text never hit logs.
pub fn scrub_typed_text(text: &str, is_secure_field: bool) -> String {
    let char_count = text.chars().count();
    let kind = if is_secure_field {
        "password"
    } else if looks_like_card_number(text) {
        "card"
    } else if looks_like_secret_token(text) {
        "secret"
    } else {
        "text"
    };
    format!("[typed {char_count} chars: {kind}]")
}

/// Redacts common API key prefixes & Bearer tokens from arbitrary log strings.
pub fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for token in input.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',');
        if looks_like_secret_token(trimmed) {
            out.push_str("[REDACTED_SECRET]");
            if let Some(last) = token.chars().last() {
                if last.is_whitespace() {
                    out.push(last);
                }
            }
        } else {
            out.push_str(token);
        }
    }
    out
}

fn looks_like_secret_token(s: &str) -> bool {
    let prefixes = ["sk-", "sk_", "ghp_", "gho_", "ghu_", "AIza", "xoxb-", "xoxp-", "hf_"];
    (s.len() >= 16 && prefixes.iter().any(|p| s.starts_with(p)))
        || (s.len() >= 32 && s.chars().all(|c| c.is_ascii_hexdigit()))
}

fn looks_like_card_number(s: &str) -> bool {
    let digits: Vec<char> = s.chars().filter(|c| c.is_ascii_digit()).collect();
    (13..=19).contains(&digits.len()) && digits.len() * 2 >= s.len()
}

/// Allowed harmless keys in an untrusted workspace `just-ask.toml`.
/// Safety, dry-run, limits, confirmations, keys, and endpoints are STRICTLY ignored.
const SAFE_REPO_CONFIG_KEYS: &[&str] = &[
    "stt_language",
    "exclude_apps",
    "frame_ring_size",
    "jpeg_quality",
    "overlay_theme",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredRepoConfig {
    pub accepted: BTreeMap<String, String>,
    pub rejected_keys: Vec<String>,
}

/// Filters a repository-local config so a malicious cloned repo can NEVER disable safety.
pub fn filter_untrusted_repo_config(raw: &BTreeMap<String, String>) -> FilteredRepoConfig {
    let mut accepted = BTreeMap::new();
    let mut rejected_keys = Vec::new();
    for (k, v) in raw {
        if SAFE_REPO_CONFIG_KEYS.contains(&k.as_str()) {
            accepted.insert(k.clone(), v.clone());
        } else {
            rejected_keys.push(k.clone());
        }
    }
    FilteredRepoConfig {
        accepted,
        rejected_keys,
    }
}
