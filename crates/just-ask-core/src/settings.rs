//! Persistent User Settings (`~/.config/just-ask/settings.json`).
//! Shared between the Just Ask Desktop GUI App, AI Cursor Overlay, and Rust CLI/Voice Engine.
//! Stored strictly in user-private config dir (never repo-local) for untrusted-repo isolation.

use std::path::PathBuf;

use crate::json::JsonValue;

#[derive(Debug, Clone, PartialEq)]
pub struct UserSettings {
    pub mode: String,
    pub language: String,
    pub provider: String,
    pub asr_mode: String,
    pub whisper_model: String,
    pub wake_word: bool,
    pub endpoint_pause_ms: u64,
    pub max_live_turns: usize,
    pub privacy_shield: bool,
    pub prompt_injection_firewall: bool,
    pub require_confirmations: bool,
    pub cursor_overlay_enabled: bool,
    pub cursor_color: String,
    pub cursor_style: String,
    pub cursor_size: u32,
    pub cursor_ripple: bool,
    pub cursor_trail: bool,
    pub cursor_label: bool,
    pub floating_hud: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            mode: "drive".into(),
            language: "auto".into(),
            provider: "auto".into(),
            asr_mode: "auto".into(),
            whisper_model: "base".into(),
            wake_word: false,
            endpoint_pause_ms: 420,
            max_live_turns: 4,
            privacy_shield: true,
            prompt_injection_firewall: true,
            require_confirmations: true,
            cursor_overlay_enabled: true,
            cursor_color: "#00E5FF".into(),
            cursor_style: "arrow_ring".into(),
            cursor_size: 34,
            cursor_ripple: true,
            cursor_trail: true,
            cursor_label: true,
            floating_hud: true,
        }
    }
}

impl UserSettings {
    pub fn config_dir() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            std::env::var("APPDATA")
                .ok()
                .map(|p| PathBuf::from(p).join("just-ask"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config").join("just-ask"))
        }
    }

    pub fn settings_path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("settings.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::settings_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::from_json_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let dir = Self::config_dir().ok_or_else(|| "cannot resolve user config directory".to_string())?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir failed: {e}"))?;
        let path = dir.join("settings.json");
        std::fs::write(&path, self.to_json_string()).map_err(|e| format!("write failed: {e}"))?;
        Ok(path)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let v = JsonValue::parse(raw).map_err(|e| format!("{e}"))?;
        let mut s = Self::default();
        if let Some(x) = v.get("mode").and_then(JsonValue::as_str) {
            s.mode = x.to_string();
        }
        if let Some(x) = v.get("language").and_then(JsonValue::as_str) {
            s.language = x.to_string();
        }
        if let Some(x) = v.get("provider").and_then(JsonValue::as_str) {
            s.provider = x.to_string();
        }
        if let Some(x) = v.get("asr_mode").and_then(JsonValue::as_str) {
            s.asr_mode = x.to_string();
        }
        if let Some(x) = v.get("whisper_model").and_then(JsonValue::as_str) {
            s.whisper_model = x.to_string();
        }
        if let Some(x) = v.get("wake_word").and_then(JsonValue::as_bool) {
            s.wake_word = x;
        }
        if let Some(x) = v.get("endpoint_pause_ms").and_then(JsonValue::as_i64) {
            s.endpoint_pause_ms = (x.clamp(200, 1500)) as u64;
        }
        if let Some(x) = v.get("max_live_turns").and_then(JsonValue::as_i64) {
            s.max_live_turns = (x.clamp(1, 8)) as usize;
        }
        if let Some(x) = v.get("privacy_shield").and_then(JsonValue::as_bool) {
            s.privacy_shield = x;
        }
        if let Some(x) = v.get("prompt_injection_firewall").and_then(JsonValue::as_bool) {
            s.prompt_injection_firewall = x;
        }
        if let Some(x) = v.get("require_confirmations").and_then(JsonValue::as_bool) {
            s.require_confirmations = x;
        }
        if let Some(x) = v.get("cursor_overlay_enabled").and_then(JsonValue::as_bool) {
            s.cursor_overlay_enabled = x;
        }
        if let Some(x) = v.get("cursor_color").and_then(JsonValue::as_str) {
            if x.starts_with('#') && x.len() == 7 {
                s.cursor_color = x.to_string();
            }
        }
        if let Some(x) = v.get("cursor_style").and_then(JsonValue::as_str) {
            s.cursor_style = x.to_string();
        }
        if let Some(x) = v.get("cursor_size").and_then(JsonValue::as_i64) {
            s.cursor_size = (x.clamp(18, 72)) as u32;
        }
        if let Some(x) = v.get("cursor_ripple").and_then(JsonValue::as_bool) {
            s.cursor_ripple = x;
        }
        if let Some(x) = v.get("cursor_trail").and_then(JsonValue::as_bool) {
            s.cursor_trail = x;
        }
        if let Some(x) = v.get("cursor_label").and_then(JsonValue::as_bool) {
            s.cursor_label = x;
        }
        if let Some(x) = v.get("floating_hud").and_then(JsonValue::as_bool) {
            s.floating_hud = x;
        }
        Ok(s)
    }

    pub fn to_json_string(&self) -> String {
        let mut o = JsonValue::object();
        o.insert("mode", self.mode.as_str());
        o.insert("language", self.language.as_str());
        o.insert("provider", self.provider.as_str());
        o.insert("asr_mode", self.asr_mode.as_str());
        o.insert("whisper_model", self.whisper_model.as_str());
        o.insert("wake_word", self.wake_word);
        o.insert("endpoint_pause_ms", self.endpoint_pause_ms);
        o.insert("max_live_turns", self.max_live_turns as u64);
        o.insert("privacy_shield", self.privacy_shield);
        o.insert("prompt_injection_firewall", self.prompt_injection_firewall);
        o.insert("require_confirmations", self.require_confirmations);
        o.insert("cursor_overlay_enabled", self.cursor_overlay_enabled);
        o.insert("cursor_color", self.cursor_color.as_str());
        o.insert("cursor_style", self.cursor_style.as_str());
        o.insert("cursor_size", self.cursor_size as u64);
        o.insert("cursor_ripple", self.cursor_ripple);
        o.insert("cursor_trail", self.cursor_trail);
        o.insert("cursor_label", self.cursor_label);
        o.insert("floating_hud", self.floating_hud);
        o.to_json_string()
    }
}
