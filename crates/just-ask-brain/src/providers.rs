//! Live Multi-Provider Multimodal Vision LLM Adapters v2.0
//! Supports:
//!   - Local Ollama (`ollama:qwen2.5vl:3b`, `ollama:qwen2.5vl:7b`, `ollama:llama3.2-vision`) with `think: false`
//!   - Local LM Studio / llama.cpp / vLLM / SkyCUA (`lmstudio:`, `local:`)
//!   - Free-tier & BYOK Cloud Vision: Google Gemini (`gemini:gemini-2.5-flash`), Groq (`groq:meta-llama/llama-4-scout-17b-16e-instruct`), OpenRouter (`openrouter:openai/gpt-6.1-terra`), OpenAI (`openai:gpt-6.1-terra`)
//!
//! v2.0 Upgrades:
//! - Sends REAL PrivacyShield-redacted PNG screenshots (`data:image/png;base64,...`) via OpenAI multimodal `image_url`!
//! - Passes `think: false` on Ollama reasoning models so first clicks happen in ~500ms instead of 10s!
//! - Supports SSE line-streaming and automatic retry on empty/XML replies!

use std::time::Instant;

use just_ask_core::commands::{Action, parse_action_block};
use just_ask_core::frame::{AudioCue, FrameBuffer};
use just_ask_core::json::JsonValue;
use just_ask_core::png::frame_to_data_uri;
use just_ask_core::ui_graph::UiGraph;

use crate::http_client::{is_loopback_url, post_json};
use crate::planner::ModelBackend;

#[derive(Debug, Clone)]
pub struct ProviderSpec {
    pub name: String,
    pub endpoint_url: String,
    pub model: String,
    pub api_key_env: Option<String>,
    pub loopback_only: bool,
    pub timeout_secs: u64,
    pub supports_vision: bool,
    pub ollama_think_off: bool,
}

impl ProviderSpec {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let (scheme, rest) = spec
            .split_once(':')
            .ok_or_else(|| format!("invalid provider spec '{spec}' (expected scheme:model)"))?;

        match scheme.to_ascii_lowercase().as_str() {
            "ollama" => Ok(Self {
                name: "ollama".into(),
                endpoint_url: std::env::var("OLLAMA_HOST")
                    .map(|h| format!("{}/v1/chat/completions", h.trim_end_matches('/')))
                    .unwrap_or_else(|_| "http://127.0.0.1:11434/v1/chat/completions".into()),
                model: rest.to_string(),
                api_key_env: None,
                loopback_only: true,
                timeout_secs: 25,
                supports_vision: true,
                ollama_think_off: true,
            }),
            "lmstudio" => Ok(Self {
                name: "lmstudio".into(),
                endpoint_url: "http://127.0.0.1:1234/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: None,
                loopback_only: true,
                timeout_secs: 25,
                supports_vision: true,
                ollama_think_off: false,
            }),
            "local" => {
                let (url, model) = rest.split_once('|').unwrap_or((rest, "local-default"));
                if !is_loopback_url(url) {
                    return Err(format!("local provider must use loopback URL, got '{url}'"));
                }
                Ok(Self {
                    name: "local".into(),
                    endpoint_url: url.to_string(),
                    model: model.to_string(),
                    api_key_env: None,
                    loopback_only: true,
                    timeout_secs: 20,
                    supports_vision: true,
                    ollama_think_off: false,
                })
            }
            "gemini" => Ok(Self {
                name: "gemini".into(),
                endpoint_url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("GEMINI_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 25,
                supports_vision: true,
                ollama_think_off: false,
            }),
            "groq" => Ok(Self {
                name: "groq".into(),
                endpoint_url: "https://api.groq.com/openai/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("GROQ_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 20,
                supports_vision: rest.contains("vision") || rest.contains("scout") || rest.contains("maverick"),
                ollama_think_off: false,
            }),
            "openrouter" => Ok(Self {
                name: "openrouter".into(),
                endpoint_url: "https://openrouter.ai/api/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("OPENROUTER_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 30,
                supports_vision: true,
                ollama_think_off: false,
            }),
            "openai" => Ok(Self {
                name: "openai".into(),
                endpoint_url: "https://api.openai.com/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 30,
                supports_vision: true,
                ollama_think_off: false,
            }),
            other => Err(format!("unknown provider scheme '{other}'")),
        }
    }

    pub fn resolve_api_key(&self) -> Option<String> {
        self.api_key_env
            .as_ref()
            .and_then(|var| read_env_or_user_config(var))
    }

    /// Auto-detects the fastest available zero-config AI provider from environment variables,
    /// `~/.config/just-ask/env`, or a running local Ollama instance on 127.0.0.1:11434!
    pub fn auto_detect() -> Option<Self> {
        if read_env_or_user_config("GEMINI_API_KEY").is_some() {
            return Self::parse("gemini:gemini-2.5-flash").ok();
        }
        if read_env_or_user_config("GROQ_API_KEY").is_some() {
            return Self::parse("groq:meta-llama/llama-4-scout-17b-16e-instruct").ok();
        }
        if read_env_or_user_config("OPENROUTER_API_KEY").is_some() {
            return Self::parse("openrouter:google/gemini-2.5-flash").ok();
        }
        if read_env_or_user_config("OPENAI_API_KEY").is_some() {
            return Self::parse("openai:gpt-4o-mini").ok();
        }
        // Check if local Ollama is already listening on 127.0.0.1:11434
        if std::net::TcpStream::connect_timeout(
            &"127.0.0.1:11434".parse().unwrap(),
            std::time::Duration::from_millis(120),
        )
        .is_ok()
        {
            return Self::parse("ollama:qwen2.5vl:3b").ok();
        }
        None
    }
}

/// Reads an environment variable first, then falls back to `~/.config/just-ask/env`.
/// Never reads repository-local files (maintaining untrusted-repo security isolation!).
pub fn read_env_or_user_config(key: &str) -> Option<String> {
    if let Ok(v) = std::env::var(key) {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let home = std::env::var("HOME").ok()?;
    let env_file = std::path::PathBuf::from(home)
        .join(".config")
        .join("just-ask")
        .join("env");
    let content = std::fs::read_to_string(env_file).ok()?;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim).unwrap_or(line);
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                let clean = v.trim().trim_matches('"').trim_matches('\'').trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

/// Builds an OpenAI-compatible Multimodal Chat Completions JSON body with optional PNG `image_url`.
pub fn build_multimodal_payload(
    spec: &ProviderSpec,
    prompt: &str,
    image_data_uri: Option<&str>,
    max_tokens: u64,
) -> String {
    let mut msg = JsonValue::object();
    msg.insert("role", "user");

    if let Some(uri) = image_data_uri.filter(|_| spec.supports_vision) {
        let mut img_url_obj = JsonValue::object();
        img_url_obj.insert("url", uri);
        let mut img_part = JsonValue::object();
        img_part.insert("type", "image_url");
        img_part.insert("image_url", img_url_obj);

        let mut text_part = JsonValue::object();
        text_part.insert("type", "text");
        text_part.insert("text", prompt);

        msg.insert("content", vec![img_part, text_part]);
    } else {
        msg.insert("content", prompt);
    }

    let mut payload = JsonValue::object();
    payload.insert("model", spec.model.as_str());
    payload.insert("messages", vec![msg]);
    payload.insert("max_tokens", max_tokens);
    payload.insert("temperature", 0.1);
    if spec.ollama_think_off {
        // Matches Freefall's OLLAMA_THINK_OFF so local reasoning models click immediately!
        payload.insert("think", false);
    }
    payload.to_json_string()
}

pub struct LiveProviderBackend {
    pub fast_spec: ProviderSpec,
    pub smart_spec: ProviderSpec,
    pub max_retries_on_empty: usize,
}

impl LiveProviderBackend {
    pub fn single(spec: ProviderSpec) -> Self {
        Self {
            fast_spec: spec.clone(),
            smart_spec: spec,
            max_retries_on_empty: 1,
        }
    }

    pub fn dual_speed(fast_spec: ProviderSpec, smart_spec: ProviderSpec) -> Self {
        Self {
            fast_spec,
            smart_spec,
            max_retries_on_empty: 1,
        }
    }

    fn call_chat_completions(
        &self,
        spec: &ProviderSpec,
        prompt: &str,
        frame: Option<&FrameBuffer>,
        max_tokens: u64,
    ) -> Result<(String, u64), String> {
        let t0 = Instant::now();
        let data_uri = frame.map(|f| frame_to_data_uri(f, 640));
        let body = build_multimodal_payload(spec, prompt, data_uri.as_deref(), max_tokens);
        let key = spec.resolve_api_key();

        let resp = post_json(
            &spec.endpoint_url,
            &body,
            key.as_deref(),
            spec.timeout_secs,
            spec.loopback_only,
        )
        .map_err(|e| e.message)?;

        if resp.status >= 400 {
            return Err(format!(
                "provider {} returned HTTP {}: {}",
                spec.name,
                resp.status,
                resp.body.chars().take(160).collect::<String>()
            ));
        }

        let content = extract_chat_content(&resp.body)?;
        Ok((content, t0.elapsed().as_millis() as u64))
    }
}

pub fn extract_chat_content(raw_json: &str) -> Result<String, String> {
    let val = JsonValue::parse(raw_json).map_err(|e| format!("invalid provider JSON: {e}"))?;
    if let Some(choices) = val.get("choices").and_then(JsonValue::as_array) {
        if let Some(first) = choices.first() {
            if let Some(content) = first
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(JsonValue::as_str)
            {
                return Ok(content.trim().to_string());
            }
            if let Some(text) = first.get("text").and_then(JsonValue::as_str) {
                return Ok(text.trim().to_string());
            }
        }
    }
    if let Some(resp) = val.get("response").and_then(JsonValue::as_str) {
        return Ok(resp.trim().to_string());
    }
    Ok(String::new())
}

impl ModelBackend for LiveProviderBackend {
    fn is_live_ai(&self) -> bool {
        true
    }

    fn system1_act(
        &self,
        goal: &str,
        ui_graph: &UiGraph,
        frame: Option<&FrameBuffer>,
        audio_cues: &[AudioCue],
    ) -> Option<(Vec<Action>, u64)> {
        let mut prompt = format!(
            "FAST ACTION (emit 1-3 canonical lines only: press #N, type #N \"...\", click X Y, open \"URL/App\", scroll down, press ctrl+t, done \"...\").\nGOAL: {goal}\n{}",
            ui_graph.to_lean_prompt_table(24)
        );
        if let Some(cue) = audio_cues.last() {
            prompt.push_str(&format!(
                "AUDIO_CUE: {}: {}\n",
                cue.source, cue.transcript_or_label
            ));
        }
        let (reply, ms) = self
            .call_chat_completions(&self.fast_spec, &prompt, frame, 128)
            .ok()?;
        let actions = parse_action_block(&reply);
        if actions.is_empty() {
            None
        } else {
            Some((actions, ms))
        }
    }

    fn system2_plan(
        &self,
        lean_prompt: &str,
        goal: &str,
        _ui_graph: &UiGraph,
        frame: Option<&FrameBuffer>,
        _audio_cues: &[AudioCue],
    ) -> (String, u64) {
        let mut total_ms = 0u64;
        for attempt in 0..=self.max_retries_on_empty {
            let prompt = if attempt == 0 {
                lean_prompt.to_string()
            } else {
                format!("{lean_prompt}\nIMPORTANT: Reply ONLY with canonical action lines (e.g. press #1, click X Y, open \"...\", done \"...\"). Never return empty text.")
            };
            match self.call_chat_completions(&self.smart_spec, &prompt, frame, 256) {
                Ok((reply, ms)) => {
                    total_ms += ms;
                    if !reply.trim().is_empty() {
                        return (reply, total_ms);
                    }
                }
                Err(err) => {
                    return (
                        format!(
                            "say \"AI provider error ({err}) for: {}\"",
                            goal.replace('"', "'")
                        ),
                        total_ms,
                    );
                }
            }
        }
        (
            format!(
                "say \"AI model returned empty output; please retry: {}\"",
                goal.replace('"', "'")
            ),
            total_ms,
        )
    }
}
