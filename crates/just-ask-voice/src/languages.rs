//! Universal Multilingual & Indic Language Registry (Hindi, English, Gujarati, Punjabi,
//! 22 Indian languages + 99+ global languages) and Streaming ASR Engine Router.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsrEngine {
    /// AI4Bharat IndicConformer Hybrid CTC-RNNT (22 official Indian languages, <80ms streaming).
    IndicConformerLocal,
    /// Whisper Large-v3-Turbo int8 (99+ global languages + Hinglish/Gujlish/Punglish code-mixing).
    WhisperV3TurboLocal,
    /// SenseVoice-Small int8 (~20ms ultra-low-latency streaming for EN/ZH/JA/KO/YUE).
    SenseVoiceLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationScriptMode {
    NativeScript,
    TransliteratedLatin,
    TranslateToEnglish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageInfo {
    pub code: &'static str,
    pub name: &'static str,
    pub native_name: &'static str,
    pub is_indic: bool,
    pub preferred_asr: AsrEngine,
}

pub const SUPPORTED_LANGUAGES: &[LanguageInfo] = &[
    LanguageInfo { code: "en", name: "English", native_name: "English", is_indic: false, preferred_asr: AsrEngine::SenseVoiceLocal },
    LanguageInfo { code: "hi", name: "Hindi", native_name: "हिन्दी", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "gu", name: "Gujarati", native_name: "ગુજરાતી", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "pa", name: "Punjabi", native_name: "ਪੰਜਾਬੀ", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "mr", name: "Marathi", native_name: "मराठी", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "bn", name: "Bengali", native_name: "বাংলা", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "ta", name: "Tamil", native_name: "தமிழ்", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "te", name: "Telugu", native_name: "తెలుగు", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "kn", name: "Kannada", native_name: "ಕನ್ನಡ", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "ml", name: "Malayalam", native_name: "മലയാളം", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "ur", name: "Urdu", native_name: "اردو", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "or", name: "Odia", native_name: "ଓଡ଼ିଆ", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "as", name: "Assamese", native_name: "অসমীয়া", is_indic: true, preferred_asr: AsrEngine::IndicConformerLocal },
    LanguageInfo { code: "es", name: "Spanish", native_name: "Español", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "fr", name: "French", native_name: "Français", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "de", name: "German", native_name: "Deutsch", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "pt", name: "Portuguese", native_name: "Português", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "ar", name: "Arabic", native_name: "العربية", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "zh", name: "Chinese", native_name: "中文", is_indic: false, preferred_asr: AsrEngine::SenseVoiceLocal },
    LanguageInfo { code: "ja", name: "Japanese", native_name: "日本語", is_indic: false, preferred_asr: AsrEngine::SenseVoiceLocal },
    LanguageInfo { code: "ko", name: "Korean", native_name: "한국어", is_indic: false, preferred_asr: AsrEngine::SenseVoiceLocal },
    LanguageInfo { code: "ru", name: "Russian", native_name: "Русский", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "it", name: "Italian", native_name: "Italiano", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "nl", name: "Dutch", native_name: "Nederlands", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "tr", name: "Turkish", native_name: "Türkçe", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
    LanguageInfo { code: "uk", name: "Ukrainian", native_name: "Українська", is_indic: false, preferred_asr: AsrEngine::WhisperV3TurboLocal },
];

pub fn lookup_language(code: &str) -> Option<&'static LanguageInfo> {
    let base = code.trim().to_ascii_lowercase();
    let base = base.split(['-', '_']).next().unwrap_or("");
    SUPPORTED_LANGUAGES.iter().find(|l| l.code == base)
}

/// Detects script/language from UTF-8 text (including native Devanagari, Gujarati,
/// Gurmukhi, Arabic, CJK, and Romanized Hinglish/Gujlish/Punglish code-mixing).
pub fn detect_language_hint(text: &str) -> &'static str {
    for ch in text.chars() {
        let cp = ch as u32;
        if (0x0900..=0x097F).contains(&cp) {
            return "hi"; // Devanagari (Hindi/Marathi)
        }
        if (0x0A80..=0x0AFF).contains(&cp) {
            return "gu"; // Gujarati
        }
        if (0x0A00..=0x0A7F).contains(&cp) {
            return "pa"; // Gurmukhi (Punjabi)
        }
        if (0x0980..=0x09FF).contains(&cp) {
            return "bn";
        }
        if (0x0B80..=0x0BFF).contains(&cp) {
            return "ta";
        }
        if (0x0C00..=0x0C7F).contains(&cp) {
            return "te";
        }
        if (0x0600..=0x06FF).contains(&cp) {
            return "ar";
        }
        if (0x4E00..=0x9FFF).contains(&cp) {
            return "zh";
        }
        if (0x3040..=0x30FF).contains(&cp) {
            return "ja";
        }
        if (0xAC00..=0xD7AF).contains(&cp) {
            return "ko";
        }
    }

    let lower = text.to_ascii_lowercase();
    // Code-mixed Romanized Gujarati markers (including 2-word Gujlish commands like "Chrome khol")
    if [
        "khol", "niche", "uper", "pachhal", "bandh", "navo", "haju", "thodu", "tamne", "moklo",
        "shodho", "lakho", "dabo", "chalu", "fari",
    ]
    .iter()
    .any(|w| has_word(&lower, w))
        && !has_word(&lower, "kholo")
        && !has_word(&lower, "neeche")
        && !has_word(&lower, "thalle")
    {
        return "gu";
    }
    // Code-mixed Romanized Punjabi markers
    if ["thalle", "utte", "kholo", "nava", "pichhe", "hor", "thoda", "labho", "bhejo", "chala"]
        .iter()
        .any(|w| has_word(&lower, w))
        && ["thalle", "utte", "nava", "hor", "labho"]
            .iter()
            .any(|w| has_word(&lower, w))
    {
        return "pa";
    }
    // Code-mixed Romanized Hindi (Hinglish) markers
    if ["kholo", "neeche", "upar", "band", "karo", "dabao", "naya", "agla", "piche", "bhejo", "likho", "dhundo", "ruko"]
        .iter()
        .any(|w| has_word(&lower, w))
    {
        return "hi";
    }
    "en"
}

/// Selects the optimal zero-cost local ASR engine given language profile & code-mixing flag.
pub fn select_asr_engine(lang_code: &str, code_switching_enabled: bool) -> AsrEngine {
    if code_switching_enabled && matches!(lang_code, "auto" | "" | "hinglish" | "gujlish" | "punglish") {
        return AsrEngine::WhisperV3TurboLocal;
    }
    match lookup_language(lang_code) {
        Some(info) => info.preferred_asr,
        None => AsrEngine::WhisperV3TurboLocal,
    }
}

pub fn has_word(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|tok| tok == needle)
}
