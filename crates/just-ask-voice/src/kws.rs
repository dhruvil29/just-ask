//! Always-On Local Multilingual Wake-Word & Kill-Word Engine (Subsystem B3).
//! Halts actuation in < 50 ms on spoken stop commands in ANY language (fixes Freefall #3699).

use crate::languages::has_word;

pub const WAKE_PHRASES: &[&str] = &[
    "just ask",
    "hey just ask",
    "ok just ask",
    "suno",
    "sambhal",
    "सुनो",
    "સાંભળો",
    "ਸੁਣੋ",
];

pub const KILL_PHRASES: &[&str] = &[
    // English
    "stop",
    "stop now",
    "cancel",
    "abort",
    "halt",
    "freeze",
    // Hindi & Hinglish
    "ruko",
    "ruk jao",
    "roko",
    "band karo",
    "bandh karo",
    "bas karo",
    "रुको",
    "रुक जाओ",
    "बंद करो",
    "रोको",
    // Gujarati & Gujlish
    "thambo",
    "ubha raho",
    "bandh kar",
    "બંધ કરો",
    "થંભો",
    "રોકો",
    // Punjabi & Punglish
    "ruk ja",
    "rok de",
    "band kar",
    "ਰੁਕੋ",
    "ਬੰਦ ਕਰੋ",
    "ਰੋਕੋ",
    // Global
    "detener",
    "para",
    "arrête",
    "stopp",
    "停止",
    "止めて",
    "توقف",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KwsEvent {
    None,
    WakeWord,
    KillWord,
}

/// Checks a partial or final transcript for immediate kill-word or wake-word triggers.
/// Kill words ALWAYS take strict priority over wake words.
pub fn detect_kws(transcript: &str) -> KwsEvent {
    let trimmed = transcript.trim();
    if trimmed.is_empty() {
        return KwsEvent::None;
    }
    let lower = trimmed.to_lowercase();

    for phrase in KILL_PHRASES {
        if lower == *phrase {
            return KwsEvent::KillWord;
        }
        if phrase.contains(' ') {
            if lower.contains(phrase) && lower.split_whitespace().count() <= 4 {
                return KwsEvent::KillWord;
            }
        } else if lower.split_whitespace().count() <= 2 && has_word(&lower, phrase) {
            return KwsEvent::KillWord;
        }
    }

    for phrase in WAKE_PHRASES {
        if lower.starts_with(phrase) || lower == *phrase {
            return KwsEvent::WakeWord;
        }
    }

    KwsEvent::None
}

/// Strips a leading wake phrase from a spoken command so `"Just Ask Chrome kholo"` -> `"Chrome kholo"`.
pub fn strip_wake_phrase(transcript: &str) -> String {
    let trimmed = transcript.trim();
    let lower = trimmed.to_lowercase();
    for phrase in WAKE_PHRASES {
        if lower.starts_with(phrase) {
            let rest = &trimmed[phrase.len()..];
            return rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ':').to_string();
        }
    }
    trimmed.to_string()
}
