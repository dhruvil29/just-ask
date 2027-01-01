//! Tier-0 Multilingual Instant Intent Engine (< 1 ms, Zero LLM).
//! Supports English, Hindi (Devanagari + Hinglish), Gujarati (Gujarati script + Gujlish),
//! Punjabi (Gurmukhi + Punglish), plus Spanish/French/German/Arabic instant commands,
//! context-aware browser shortcuts, and speculative partial-transcript prefetching.

use just_ask_core::commands::{Action, Platform, ScrollDirection};
use just_ask_core::ui_graph::UiGraph;

use crate::kws::{KwsEvent, detect_kws, strip_wake_phrase};
use crate::languages::detect_language_hint;

#[derive(Debug, Clone, PartialEq)]
pub struct IntentMatch {
    pub action: Action,
    pub detected_lang: &'static str,
    pub confidence: f32,
    pub canonical_label: String,
    pub tier0_instant: bool,
}

#[derive(Debug, Default, Clone)]
pub struct InstantContext {
    pub platform: Option<Platform>,
    pub is_browser: bool,
    pub last_action: Option<Action>,
}

/// Attempts deterministic Tier-0 matching in < 1 ms without invoking any LLM.
pub fn match_instant_intent(utterance: &str, ctx: &InstantContext) -> Option<IntentMatch> {
    let stripped = strip_wake_phrase(utterance);
    let trimmed = strip_polite_prefix(stripped.trim());
    if trimmed.is_empty() {
        return None;
    }

    let lang = detect_language_hint(trimmed);
    let platform = ctx.platform.unwrap_or_else(Platform::current);
    let mod_key = platform.primary_modifier();

    // 1. Kill-word check first (highest priority, <0.1ms)
    if detect_kws(trimmed) == KwsEvent::KillWord {
        return Some(hit(Action::StopAll, lang, 1.0, "stop_all"));
    }

    let lower = trimmed.to_lowercase();
    let norm = normalize_multilingual_tokens(&lower);

    // 2. Repeat / "again" / "a little more" / "thoda aur" / "haju thodu" / "hor thoda"
    if matches_any(
        &norm,
        &[
            "again",
            "more",
            "a little more",
            "repeat",
            "thoda aur",
            "aur",
            "phir se",
            "haju thodu",
            "fari thi",
            "hor thoda",
            "dobara",
        ],
    ) {
        if let Some(last) = &ctx.last_action {
            return Some(hit(last.clone(), lang, 0.96, "repeat_last"));
        }
    }

    // 3. Scroll commands (EN / HI / GU / PA / ES / FR / DE)
    if contains_any(&norm, &["scroll", "स्क्रॉल", "સ્ક્રોલ", "ਸਕ੍ਰੋਲ"]) {
        if contains_any(&norm, &["down", "neeche", "niche", "thalle", "नीचे", "નીચે", "ਥੱਲੇ", "abajo", "bas"]) {
            let amt = extract_scroll_amount(&norm);
            return Some(hit(Action::Scroll { direction: ScrollDirection::Down, amount: amt }, lang, 0.99, "scroll_down"));
        }
        if contains_any(&norm, &["up", "upar", "uper", "utte", "ऊपर", "ઉપર", "ਉੱਤੇ", "arriba", "haut"]) {
            let amt = extract_scroll_amount(&norm);
            return Some(hit(Action::Scroll { direction: ScrollDirection::Up, amount: amt }, lang, 0.99, "scroll_up"));
        }
        if contains_any(&norm, &["left", "baaye", "dabi", "khabe", "बाएं", "ડાબી", "ਖੱਬੇ"]) {
            return Some(hit(Action::Scroll { direction: ScrollDirection::Left, amount: 3 }, lang, 0.98, "scroll_left"));
        }
        if contains_any(&norm, &["right", "daaye", "jamni", "sajje", "दाएं", "જમણી", "ਸੱਜੇ"]) {
            return Some(hit(Action::Scroll { direction: ScrollDirection::Right, amount: 3 }, lang, 0.98, "scroll_right"));
        }
    }
    // Natural short Indic scroll phrasing ("neeche jao", "niche jao", "thalle jao", "upar jao")
    if matches_any(&norm, &["neeche jao", "niche jao", "thalle jao", "नीचे जाओ", "નીચે જાઓ", "ਥੱਲੇ ਜਾਓ", "page down"]) {
        return Some(hit(Action::Scroll { direction: ScrollDirection::Down, amount: 5 }, lang, 0.95, "scroll_down"));
    }
    if matches_any(&norm, &["upar jao", "uper jao", "utte jao", "ऊपर जाओ", "ઉપર જાઓ", "ਉੱਤੇ ਜਾਓ", "page up"]) {
        return Some(hit(Action::Scroll { direction: ScrollDirection::Up, amount: 5 }, lang, 0.95, "scroll_up"));
    }

    // 4. Browser-scoped instant shortcuts (only run locally in a browser, matching Freefall fix)
    if ctx.is_browser {
        if contains_any(&norm, &["new tab", "naya tab", "navo tab", "nava tab", "नया टैब", "નવો ટેબ", "ਨਵਾਂ ਟੈਬ"]) {
            return Some(hit(Action::PressKey { combo: format!("{mod_key}+t") }, lang, 0.99, "new_tab"));
        }
        if contains_any(&norm, &["close tab", "tab band", "tab bandh", "टैब बंद", "ટેબ બંધ", "ਟੈਬ ਬੰਦ"]) {
            return Some(hit(Action::PressKey { combo: format!("{mod_key}+w") }, lang, 0.99, "close_tab"));
        }
        if contains_any(&norm, &["next tab", "agla tab", "aagal tab", "अगला टैब", "આગળ ટેબ", "ਅਗਲਾ ਟੈਬ"]) {
            return Some(hit(Action::PressKey { combo: "ctrl+tab".into() }, lang, 0.98, "next_tab"));
        }
        if contains_any(&norm, &["previous tab", "prev tab", "pichla tab", "pachhal tab", "पिछला टैब", "પાછળ ટેબ"]) {
            return Some(hit(Action::PressKey { combo: "ctrl+shift+tab".into() }, lang, 0.98, "prev_tab"));
        }
        if matches_any(&norm, &["reload", "refresh", "refresh karo", "reload karo", "રીફ્રेश કરો", "रीफ्रेश करो", "ਰੀਫ੍ਰੈਸ਼ ਕਰੋ"]) {
            return Some(hit(Action::PressKey { combo: format!("{mod_key}+r") }, lang, 0.99, "reload"));
        }
        if matches_any(&norm, &["go back", "back", "piche jao", "pachhal jao", "pichhe jao", "पीछे जाओ", "પાછળ જાઓ", "ਪਿੱਛੇ ਜਾਓ"]) {
            let combo = if platform == Platform::MacOS { "cmd+[".into() } else { "alt+left".into() };
            return Some(hit(Action::PressKey { combo }, lang, 0.98, "browser_back"));
        }
        if matches_any(&norm, &["go forward", "forward", "aage jao", "aagal jao", "आगे जाओ", "આગળ જાઓ", "ਅੱਗੇ ਜਾਓ"]) {
            let combo = if platform == Platform::MacOS { "cmd+]".into() } else { "alt+right".into() };
            return Some(hit(Action::PressKey { combo }, lang, 0.98, "browser_forward"));
        }
        if matches_any(&norm, &["find", "open find", "find bar", "dhundo", "shodho", "labho", "ढूंढो", "શોધો", "ਲੱਭੋ"]) {
            return Some(hit(Action::PressKey { combo: format!("{mod_key}+f") }, lang, 0.97, "browser_find"));
        }
    }

    // 5. Universal OS editing, zoom & window shortcuts (all languages)
    if matches_any(&norm, &["zoom in", "bada karo", "motu karo", "vadda karo", "बड़ा करो", "મોટું કરો", "ਵੱਡਾ કરો"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+=") }, lang, 0.98, "zoom_in"));
    }
    if matches_any(&norm, &["zoom out", "chhota karo", "nanu karo", "chota karo", "छोटा करो", "નાનું કરો", "ਛੋਟਾ કરો"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+-") }, lang, 0.98, "zoom_out"));
    }
    if matches_any(&norm, &["undo", "undo karo", "wapas karo", "वापस करो", "અનડૂ કરો", "ਅਨਡੂ ਕਰੋ"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+z") }, lang, 0.99, "undo"));
    }
    if matches_any(&norm, &["redo", "redo karo"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+shift+z") }, lang, 0.99, "redo"));
    }
    if matches_any(&norm, &["copy", "copy karo", "कॉपी करो", "કોપી કરો", "ਕਾਪੀ કરો"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+c") }, lang, 0.99, "copy"));
    }
    if matches_any(&norm, &["paste", "paste karo", "पेस्ट करो", "પેસ્ટ કરો", "ਪੇਸਟ કરો"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+v") }, lang, 0.99, "paste"));
    }
    if matches_any(&norm, &["select all", "sab select karo", "badhu select karo", "sara select karo"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+a") }, lang, 0.98, "select_all"));
    }
    if matches_any(&norm, &["save", "save karo", "सेव करो", "સેવ કરો", "ਸੇਵ ਕਰੋ"]) {
        return Some(hit(Action::PressKey { combo: format!("{mod_key}+s") }, lang, 0.98, "save"));
    }
    if matches_any(&norm, &["press enter", "enter", "enter dabao", "enter dabo", "एंटर दबाओ", "એન્ટર દબાવો"]) {
        return Some(hit(Action::PressKey { combo: "enter".into() }, lang, 0.99, "press_enter"));
    }

    // 6. Explicit key press ("press cmd+t", "press ctrl+l")
    if let Some(rest) = lower.strip_prefix("press ") {
        let k = rest.trim();
        if !k.is_empty() && !k.contains(' ') {
            return Some(hit(Action::PressKey { combo: k.to_string() }, lang, 0.98, "press_key"));
        }
    }

    // 7. Instant YouTube / Google search in EN/HI/GU/PA ("search youtube for ...", "youtube par ... chalao", "google search ...")
    if let Some(url) = extract_web_search_url(trimmed) {
        return Some(hit(Action::OpenTarget { target: url }, lang, 0.98, "web_search"));
    }

    // 8. Instant Volume / Media controls ("volume up", "volume down", "mute", "awaz badhao", "awaz kam karo")
    if matches_any(&norm, &["volume up", "increase volume", "awaz badhao", "avaj vadharo", "आवाज़ बढ़ाओ", "અવાજ વધારો"]) {
        return Some(hit(Action::PressKey { combo: "XF86AudioRaiseVolume".into() }, lang, 0.98, "volume_up"));
    }
    if matches_any(&norm, &["volume down", "decrease volume", "awaz kam karo", "avaj ochho kar", "आवाज़ कम करो", "અવાજ ઓછો કરો"]) {
        return Some(hit(Action::PressKey { combo: "XF86AudioLowerVolume".into() }, lang, 0.98, "volume_down"));
    }
    if matches_any(&norm, &["mute", "unmute", "mute karo", "awaz band karo", "म्यूट करो"]) {
        return Some(hit(Action::PressKey { combo: "XF86AudioMute".into() }, lang, 0.98, "volume_mute"));
    }
    if matches_any(&norm, &["play", "pause", "play pause", "chalao", "rok do"]) {
        return Some(hit(Action::PressKey { combo: "XF86AudioPlay".into() }, lang, 0.96, "media_play_pause"));
    }

    // 9. Open app or well-known website (EN: "open YouTube", "open Chrome", HI: "YouTube kholo", GU: "Chrome khol", PA: "Chrome ਖੋਲ੍ਹੋ")
    if let Some(app) = extract_open_app_target(trimmed) {
        return Some(hit(Action::OpenTarget { target: app }, lang, 0.97, "open_app"));
    }

    // 10. Quit app (always routed through SafetyGate confirmation!)
    if let Some(app) = extract_quit_app_target(trimmed) {
        return Some(hit(Action::QuitApp { app }, lang, 0.97, "quit_app"));
    }

    // 11. Direct dictation / type ("type hello world", "likho Namaste", "lakho Kem cho")
    if let Some(payload) = extract_type_payload(trimmed) {
        return Some(hit(Action::TypeText { text: payload }, lang, 0.96, "type_text"));
    }

    // 12. Direct named button press ("click Search", "Search par click karo", "Search button dabao")
    if let Some(target) = extract_named_click_target(trimmed) {
        return Some(hit(Action::ElNamedPress { name: target }, lang, 0.94, "named_press"));
    }

    None
}

/// Speculative Prefetcher (Subsystem B6): evaluates partial speech transcripts while
/// the user is still speaking to pre-resolve UI elements and warm safety checks.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeculativeHint {
    pub predicted_action: Option<Action>,
    pub predicted_element_id: Option<u32>,
    pub likely_needs_confirmation: bool,
    pub is_semantically_complete: bool,
}

pub fn speculative_prefetch(partial_transcript: &str, ui_graph: &UiGraph, ctx: &InstantContext) -> SpeculativeHint {
    let trimmed = partial_transcript.trim();
    if let Some(m) = match_instant_intent(trimmed, ctx) {
        let needs_conf = matches!(m.action, Action::QuitApp { .. });
        let el_id = match &m.action {
            Action::ElNamedPress { name } => ui_graph.resolve_target(name, None).map(|(e, _)| e.id),
            _ => None,
        };
        return SpeculativeHint {
            predicted_action: Some(m.action),
            predicted_element_id: el_id,
            likely_needs_confirmation: needs_conf,
            is_semantically_complete: m.confidence >= 0.94,
        };
    }

    // Check if partial speech mentions any visible button/field in the current UI graph
    let lower = trimmed.to_lowercase();
    let likely_risky = contains_any(
        &lower,
        &["send", "delete", "remove", "pay", "buy", "bhejo", "moklo", "delete karo", "hatao", "quit"],
    );

    let mut matched_el = None;
    for el in &ui_graph.elements {
        if !el.visible || !el.enabled || el.is_secure {
            continue;
        }
        let name = el.effective_name().to_lowercase();
        if name.len() >= 3 && lower.contains(&name) {
            matched_el = Some(el.id);
            break;
        }
    }

    SpeculativeHint {
        predicted_action: matched_el.map(|id| Action::ElPress { id }),
        predicted_element_id: matched_el,
        likely_needs_confirmation: likely_risky,
        is_semantically_complete: false,
    }
}

fn hit(action: Action, lang: &'static str, confidence: f32, label: &str) -> IntentMatch {
    IntentMatch {
        action,
        detected_lang: lang,
        confidence,
        canonical_label: label.to_string(),
        tier0_instant: true,
    }
}

fn strip_polite_prefix(s: &str) -> &str {
    let lower = s.to_lowercase();
    for prefix in [
        "please ",
        "kindly ",
        "can you please ",
        "can you ",
        "could you ",
        "zara ",
        "jara ",
        "kripya ",
        "कृपया ",
        "મહેરબાની કરીને ",
        "ਕਿਰਪਾ ਕਰਕੇ ",
    ] {
        if lower.starts_with(prefix) {
            return s[prefix.len()..].trim();
        }
    }
    s
}

fn normalize_multilingual_tokens(s: &str) -> String {
    s.trim()
        .trim_matches(|c: char| matches!(c, '.' | '!' | '?' | ',' | '।'))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn matches_any(s: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| s == *p)
}

fn contains_any(s: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| s.contains(n))
}

fn extract_scroll_amount(norm: &str) -> i32 {
    for tok in norm.split_whitespace() {
        if let Ok(n) = tok.parse::<i32>() {
            return n.clamp(1, 30);
        }
    }
    if contains_any(norm, &["a lot", "fast", "bahut", "ghano", "zyada", "bahut zyada"]) {
        8
    } else if contains_any(norm, &["a little", "slightly", "thoda", "thodu"]) {
        2
    } else {
        4
    }
}

fn extract_open_app_target(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(['.', '!', '?', '।']);
    let lower = trimmed.to_lowercase();

    // Prefix forms: "open Chrome", "launch Safari", "kholo Chrome", "खोलो Chrome"
    for prefix in ["open ", "launch ", "start ", "kholo ", "khol ", "खोलो ", "ખોલો ", "ਖੋਲ੍ਹੋ "] {
        if lower.starts_with(prefix) {
            let target = trimmed[prefix.len()..].trim();
            if !target.is_empty() && target.split_whitespace().count() <= 3 && !target.contains(" and ") && !target.contains(" aur ") {
                return Some(canonical_app_name(target));
            }
        }
    }
    // Suffix forms (SOV order in Hindi/Gujarati/Punjabi!): "Chrome kholo", "क्रोम खोलो", "Chrome ખોલો", "Chrome ਖੋਲ੍ਹੋ"
    for suffix in [" kholo", " khol", " chalu karo", " chalu kar", " खोलो", " चालू करो", " ખોલો", " ચાલુ કરો", " ਖੋਲ੍ਹੋ", " ਚਲਾਓ"] {
        if lower.ends_with(suffix) {
            let cut = trimmed.len() - suffix.len();
            let target = trimmed[..cut].trim();
            if !target.is_empty() && target.split_whitespace().count() <= 3 && !target.contains(" aur ") && !target.contains(" ane ") && !target.contains(" ate ") {
                return Some(canonical_app_name(target));
            }
        }
    }
    None
}

fn extract_quit_app_target(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(['.', '!', '?', '।']);
    let lower = trimmed.to_lowercase();
    for prefix in ["quit ", "close app ", "exit "] {
        if lower.starts_with(prefix) {
            let target = trimmed[prefix.len()..].trim();
            if !target.is_empty() && target.split_whitespace().count() <= 3 {
                return Some(canonical_app_name(target));
            }
        }
    }
    for suffix in [" band karo", " bandh karo", " bandh kar", " बंद करो", " બંધ કરો", " ਬੰਦ ਕਰੋ"] {
        if lower.ends_with(suffix) {
            let cut = trimmed.len() - suffix.len();
            let target = trimmed[..cut].trim();
            if !target.is_empty() && target.split_whitespace().count() <= 3 && !target.eq_ignore_ascii_case("tab") {
                return Some(canonical_app_name(target));
            }
        }
    }
    None
}

fn extract_type_payload(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_lowercase();
    for prefix in ["type ", "write ", "dictate ", "likho ", "lakho ", "लिखो ", "લખો ", "ਲਿਖੋ "] {
        if lower.starts_with(prefix) {
            let payload = trimmed[prefix.len()..].trim();
            if !payload.is_empty() {
                return Some(payload.to_string());
            }
        }
    }
    None
}

fn extract_named_click_target(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(['.', '!', '?', '।']);
    let lower = trimmed.to_lowercase();
    for prefix in ["click ", "press button ", "tap "] {
        if lower.starts_with(prefix) {
            let target = trimmed[prefix.len()..].trim();
            // Do not intercept coordinate clicks like "click 100 200"
            if !target.is_empty()
                && !target.chars().next().is_some_and(|c| c.is_ascii_digit())
                && target.split_whitespace().count() <= 4
            {
                return Some(target.trim_end_matches(" button").trim().to_string());
            }
        }
    }
    for suffix in [" par click karo", " pe click karo", " click karo", " dabao", " dabo", " પર ક્લિક કરો", " દબાવો", " पर क्लिक करो", " दबाओ", " ਤੇ ਕਲਿੱਕ ਕਰੋ", " ਦਬਾਓ"] {
        if lower.ends_with(suffix) {
            let cut = trimmed.len() - suffix.len();
            let target = trimmed[..cut]
                .trim()
                .trim_end_matches(" button")
                .trim_end_matches(" बटन")
                .trim_end_matches(" બટન")
                .trim();
            if !target.is_empty() && target.split_whitespace().count() <= 4 {
                return Some(target.to_string());
            }
        }
    }
    None
}

fn extract_web_search_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(['.', '!', '?', '।']);
    let lower = trimmed.to_lowercase();

    // YouTube search: "search youtube for lofi", "play lofi on youtube", "youtube search lofi"
    for prefix in [
        "search youtube for ",
        "youtube search ",
        "search on youtube ",
        "play on youtube ",
        "youtube par ",
        "youtube pe ",
    ] {
        if lower.starts_with(prefix) {
            let mut q = trimmed[prefix.len()..].trim().to_string();
            for trail in [" chalao", " search karo", " play karo", " chalu karo"] {
                if q.to_lowercase().ends_with(trail) {
                    q.truncate(q.len() - trail.len());
                }
            }
            let q = q.trim();
            if !q.is_empty() {
                return Some(format!(
                    "https://www.youtube.com/results?search_query={}",
                    url_encode(q)
                ));
            }
        }
    }
    if lower.starts_with("play ") && lower.ends_with(" on youtube") {
        let q = trimmed[5..trimmed.len() - " on youtube".len()].trim();
        if !q.is_empty() {
            return Some(format!(
                "https://www.youtube.com/results?search_query={}",
                url_encode(q)
            ));
        }
    }

    // Google search: "google weather in toronto", "search google for rust", "google par weather search karo"
    for prefix in [
        "search google for ",
        "google search ",
        "google for ",
        "google ",
        "google par ",
        "google pe ",
    ] {
        if lower.starts_with(prefix) {
            let mut q = trimmed[prefix.len()..].trim().to_string();
            for trail in [" search karo", " dhundo", " shodho", " labho"] {
                if q.to_lowercase().ends_with(trail) {
                    q.truncate(q.len() - trail.len());
                }
            }
            let q = q.trim();
            if !q.is_empty() && !q.eq_ignore_ascii_case("chrome") && !q.eq_ignore_ascii_case("kholo") {
                return Some(format!("https://www.google.com/search?q={}", url_encode(q)));
            }
        }
    }

    None
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(*b as char),
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn canonical_app_name(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "क्रोम" | "ક્રોમ" | "ਕ੍ਰੋਮ" | "chrome" | "google chrome" => "Chrome".into(),
        "सफारी" | "સફારી" | "safari" => "Safari".into(),
        "फ़ायरफ़ॉक्स" | "firefox" => "Firefox".into(),
        "कैलकुलेटर" | "કેલ્ક્યુલેટર" | "ਕੈਲਕੁਲੇਟਰ" | "calculator" => "Calculator".into(),
        "नोट्स" | "નોટ્સ" | "notes" => "Notes".into(),
        "टर्मिनल" | "ટર્મિનલ" | "terminal" => "Terminal".into(),
        "सेटिंग्स" | "સેટિંગ્સ" | "ਸੈਟਿੰਗਾਂ" | "settings" => "Settings".into(),
        "youtube" | "यूट्यूब" | "યુટ્યુબ" | "ਯੂਟਿਊਬ" => "https://www.youtube.com".into(),
        "google" | "गूगल" | "ગૂગલ" => "https://www.google.com".into(),
        "gmail" | "जीमेल" => "https://mail.google.com".into(),
        "github" => "https://github.com".into(),
        "chatgpt" => "https://chatgpt.com".into(),
        "whatsapp" | "व्हाट्सएप" | "વોટ્સએપ" => "https://web.whatsapp.com".into(),
        "spotify" => "https://open.spotify.com".into(),
        "google maps" | "maps" => "https://maps.google.com".into(),
        _ => raw.trim().to_string(),
    }
}
