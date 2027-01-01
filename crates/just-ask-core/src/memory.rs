//! Compact Rolling Context + On-Demand Episodic Recall (MiniSkydive-inspired C5)
//! and Deterministic Workflow Macro Learner (C6).

use std::collections::HashMap;

use crate::commands::Action;

#[derive(Debug, Clone)]
pub struct InteractionEpisode {
    pub step: u32,
    pub timestamp_ms: u64,
    pub user_goal: String,
    pub app_name: String,
    pub action_summary: String,
    pub verified: bool,
    pub raw_observation: String,
}

/// Keeps working prompt context tightly bounded (default <= 8 recent steps) while
/// preserving full raw history for on-demand keyword/entity recall without context bloat.
pub struct RollingMemory {
    window_size: usize,
    episodes: Vec<InteractionEpisode>,
    facts: HashMap<String, String>,
    macros: HashMap<String, WorkflowMacro>,
}

#[derive(Debug, Clone)]
pub struct WorkflowMacro {
    pub trigger_phrase: String,
    pub app_name: String,
    pub steps: Vec<Action>,
    pub success_count: u32,
}

impl RollingMemory {
    pub fn new(window_size: usize) -> Self {
        Self {
            window_size: window_size.max(2),
            episodes: Vec::new(),
            facts: HashMap::new(),
            macros: HashMap::new(),
        }
    }

    pub fn record(&mut self, ep: InteractionEpisode) {
        self.episodes.push(ep);
    }

    pub fn remember_fact(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.facts.insert(key.into().to_ascii_lowercase(), value.into());
    }

    pub fn recall_fact(&self, key: &str) -> Option<&str> {
        self.facts.get(&key.to_ascii_lowercase()).map(|s| s.as_str())
    }

    /// On-demand recall of older raw interaction history matching any query term.
    pub fn recall_episodes(&self, query: &str, limit: usize) -> Vec<&InteractionEpisode> {
        let terms: Vec<String> = query
            .to_ascii_lowercase()
            .split_whitespace()
            .filter(|w| w.len() >= 3)
            .map(String::from)
            .collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(&InteractionEpisode, usize)> = self
            .episodes
            .iter()
            .filter_map(|ep| {
                let hay = format!(
                    "{} {} {} {}",
                    ep.user_goal, ep.app_name, ep.action_summary, ep.raw_observation
                )
                .to_ascii_lowercase();
                let score = terms.iter().filter(|t| hay.contains(t.as_str())).count();
                (score > 0).then_some((ep, score))
            })
            .collect();
        hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.step.cmp(&a.0.step)));
        hits.into_iter().take(limit).map(|(ep, _)| ep).collect()
    }

    /// Builds a compact rolling summary for the lean (~400-token) planner prompt.
    pub fn build_compact_context(&self, current_query: &str) -> String {
        let mut out = String::new();
        if !self.facts.is_empty() {
            out.push_str("FACTS: ");
            for (k, v) in &self.facts {
                out.push_str(&format!("{k}={v}; "));
            }
            out.push('\n');
        }
        let start = self.episodes.len().saturating_sub(self.window_size);
        for ep in &self.episodes[start..] {
            out.push_str(&format!(
                "[s{}] {} -> {} ({})\n",
                ep.step,
                ep.app_name,
                ep.action_summary,
                if ep.verified { "ok" } else { "unverified" }
            ));
        }
        // Pull at most 2 older recalled episodes if relevant
        if start > 0 {
            let recalled = self.recall_episodes(current_query, 2);
            for ep in recalled {
                if (ep.step as usize) < start {
                    out.push_str(&format!(
                        "[recall s{}] {}: {}\n",
                        ep.step, ep.action_summary, ep.raw_observation
                    ));
                }
            }
        }
        out
    }

    /// Compiles a verified multi-step trace into a deterministic zero-LLM replayable macro (C6).
    pub fn learn_macro(&mut self, trigger: impl Into<String>, app: impl Into<String>, steps: Vec<Action>) {
        if steps.is_empty() {
            return;
        }
        let key = trigger.into().trim().to_ascii_lowercase();
        let entry = self.macros.entry(key.clone()).or_insert_with(|| WorkflowMacro {
            trigger_phrase: key,
            app_name: app.into(),
            steps: steps.clone(),
            success_count: 0,
        });
        entry.steps = steps;
        entry.success_count += 1;
    }

    pub fn lookup_macro(&self, utterance: &str) -> Option<&WorkflowMacro> {
        let key = utterance.trim().to_ascii_lowercase();
        self.macros.get(&key)
    }

    pub fn total_episodes(&self) -> usize {
        self.episodes.len()
    }
}
