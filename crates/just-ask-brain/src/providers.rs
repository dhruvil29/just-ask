//! Live Multi-Provider LLM Adapters (Ollama, llama.cpp, LM Studio, vLLM,
//! Gemini Free Tier, Groq Free Tier, OpenRouter, OpenAI).
//! - API keys are read strictly from environment variables at call time (never disk/logs).
//! - Supports automatic empty-reply retry (fixes Freefall #3722).
//! - Supports sticky escalation from fast System-1 model to stronger System-2 model.

use std::time::Instant;

use just_ask_core::commands::{Action, parse_action_block};
use just_ask_core::frame::AudioCue;
use just_ask_core::json::JsonValue;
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
}

impl ProviderSpec {
    /// Parses compact provider specs like:
    ///   - `ollama:qwen2.5-vl:7b`
    ///   - `local:http://127.0.0.1:8080/v1/chat/completions|skycua-9b`
    ///   - `lmstudio:qwen2.5-vl-7b`
    ///   - `gemini:gemini-2.5-flash`
    ///   - `groq:llama-3.3-70b-versatile`
    ///   - `openrouter:openai/gpt-6.1-terra`
    ///   - `openai:gpt-6.1-terra`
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
                timeout_secs: 20,
            }),
            "lmstudio" => Ok(Self {
                name: "lmstudio".into(),
                endpoint_url: "http://127.0.0.1:1234/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: None,
                loopback_only: true,
                timeout_secs: 20,
            }),
            "local" => {
                let (url, model) = rest
                    .split_once('|')
                    .unwrap_or((rest, "local-default"));
                if !is_loopback_url(url) {
                    return Err(format!("local provider must use loopback URL, got '{url}'"));
                }
                Ok(Self {
                    name: "local".into(),
                    endpoint_url: url.to_string(),
                    model: model.to_string(),
                    api_key_env: None,
                    loopback_only: true,
                    timeout_secs: 15,
                })
            }
            "gemini" => Ok(Self {
                name: "gemini".into(),
                endpoint_url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("GEMINI_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 25,
            }),
            "groq" => Ok(Self {
                name: "groq".into(),
                endpoint_url: "https://api.groq.com/openai/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("GROQ_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 20,
            }),
            "openrouter" => Ok(Self {
                name: "openrouter".into(),
                endpoint_url: "https://openrouter.ai/api/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("OPENROUTER_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 30,
            }),
            "openai" => Ok(Self {
                name: "openai".into(),
                endpoint_url: "https://api.openai.com/v1/chat/completions".into(),
                model: rest.to_string(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                loopback_only: false,
                timeout_secs: 30,
            }),
            other => Err(format!("unknown provider scheme '{other}'")),
        }
    }

    pub fn resolve_api_key(&self) -> Option<String> {
        self.api_key_env
            .as_ref()
            .and_then(|var| std::env::var(var).ok())
            .filter(|v| !v.trim().is_empty())
    }
}

/// Live Dual-Speed OpenAI-Compatible Backend supporting separate fast System-1
/// and deliberative System-2 providers (e.g., local Ollama/SkyCUA + optional escalation).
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

    fn call_chat_completions(&self, spec: &ProviderSpec, prompt: &str, max_tokens: u64) -> Result<(String, u64), String> {
        let t0 = Instant::now();
        let mut msg = JsonValue::object();
        msg.insert("role", "user");
        msg.insert("content", prompt);

        let mut payload = JsonValue::object();
        payload.insert("model", spec.model.as_str());
        payload.insert("messages", vec![msg]);
        payload.insert("max_tokens", max_tokens);
        payload.insert("temperature", 0.1);

        let body = payload.to_json_string();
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
            return Err(format!("provider {} returned HTTP {}", spec.name, resp.status));
        }

        let content = extract_chat_content(&resp.body)?;
        Ok((content, t0.elapsed().as_millis() as u64))
    }
}

/// Extracts `choices[0].message.content` (or fallback `response` for native Ollama) from JSON.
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
    fn system1_act(
        &self,
        goal: &str,
        ui_graph: &UiGraph,
        audio_cues: &[AudioCue],
    ) -> Option<(Vec<Action>, u64)> {
        let mut prompt = format!(
            "FAST ACTION (emit 1-2 canonical lines only, no explanation).\nGOAL: {goal}\n{}",
            ui_graph.to_lean_prompt_table(20)
        );
        if let Some(cue) = audio_cues.last() {
            prompt.push_str(&format!("AUDIO_CUE: {}: {}\n", cue.source, cue.transcript_or_label));
        }
        let (reply, ms) = self.call_chat_completions(&self.fast_spec, &prompt, 96).ok()?;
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
        _audio_cues: &[AudioCue],
    ) -> (String, u64) {
        let mut total_ms = 0u64;
        for attempt in 0..=self.max_retries_on_empty {
            let prompt = if attempt == 0 {
                lean_prompt.to_string()
            } else {
                // Retry with explicit low-effort direct-action nudge (fixes Freefall #3722 empty local replies)
                format!("{lean_prompt}\nIMPORTANT: Reply ONLY with canonical action lines (e.g. press #1 or say \"...\"). Do not return an empty reply.")
            };
            match self.call_chat_completions(&self.smart_spec, &prompt, 256) {
                Ok((reply, ms)) => {
                    total_ms += ms;
                    if !reply.trim().is_empty() {
                        return (reply, total_ms);
                    }
                }
                Err(err) => {
                    return (
                        format!("say \"Provider unavailable ({err}); local fallback active for: {}\"", goal.replace('"', "'")),
                        total_ms,
                    );
                }
            }
        }
        (
            format!("say \"Local reasoning model returned empty output; please retry: {}\"", goal.replace('"', "'")),
            total_ms,
        )
    }
}
