//! Tamper-Evident SHA-256 Hash-Chained Local Audit Trail (Subsystem G2).
//! Solves OpenAI Skydive's enterprise audit-trail gap while never storing passwords,
//! API keys, or raw screen frames.

use just_ask_core::json::JsonValue;
use just_ask_core::sha256::sha256_hex;
use just_ask_safety::policy::redact_secrets;

const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub actor: String,
    pub mode: String,
    pub verb: String,
    pub decision: String,
    pub detail: String,
    pub prev_hash: String,
    pub entry_hash: String,
}

impl AuditEntry {
    fn compute_hash(
        seq: u64,
        timestamp_ms: u64,
        actor: &str,
        mode: &str,
        verb: &str,
        decision: &str,
        detail: &str,
        prev_hash: &str,
    ) -> String {
        let payload = format!(
            "{seq}|{timestamp_ms}|{actor}|{mode}|{verb}|{decision}|{detail}|{prev_hash}"
        );
        sha256_hex(payload.as_bytes())
    }

    pub fn to_json(&self) -> JsonValue {
        let mut obj = JsonValue::object();
        obj.insert("seq", self.seq);
        obj.insert("timestamp_ms", self.timestamp_ms);
        obj.insert("actor", self.actor.as_str());
        obj.insert("mode", self.mode.as_str());
        obj.insert("verb", self.verb.as_str());
        obj.insert("decision", self.decision.as_str());
        obj.insert("detail", self.detail.as_str());
        obj.insert("prev_hash", self.prev_hash.as_str());
        obj.insert("entry_hash", self.entry_hash.as_str());
        obj
    }
}

pub struct AuditChain {
    entries: Vec<AuditEntry>,
}

impl Default for AuditChain {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditChain {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn append(
        &mut self,
        timestamp_ms: u64,
        actor: &str,
        mode: &str,
        verb: &str,
        decision: &str,
        raw_detail: &str,
    ) -> &AuditEntry {
        let seq = self.entries.len() as u64 + 1;
        let prev_hash = self
            .entries
            .last()
            .map(|e| e.entry_hash.clone())
            .unwrap_or_else(|| GENESIS_HASH.to_string());
        let detail = redact_secrets(raw_detail);
        let entry_hash = AuditEntry::compute_hash(
            seq,
            timestamp_ms,
            actor,
            mode,
            verb,
            decision,
            &detail,
            &prev_hash,
        );
        self.entries.push(AuditEntry {
            seq,
            timestamp_ms,
            actor: actor.to_string(),
            mode: mode.to_string(),
            verb: verb.to_string(),
            decision: decision.to_string(),
            detail,
            prev_hash,
            entry_hash,
        });
        self.entries.last().unwrap()
    }

    pub fn entries(&self) -> &[AuditEntry] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut [AuditEntry] {
        &mut self.entries
    }

    /// Cryptographically verifies every link in the audit chain.
    pub fn verify_chain(&self) -> Result<(), String> {
        let mut expected_prev = GENESIS_HASH.to_string();
        for (idx, e) in self.entries.iter().enumerate() {
            let expected_seq = idx as u64 + 1;
            if e.seq != expected_seq {
                return Err(format!("sequence gap at index {idx}: got {}", e.seq));
            }
            if e.prev_hash != expected_prev {
                return Err(format!("broken chain link at seq {}", e.seq));
            }
            let recomputed = AuditEntry::compute_hash(
                e.seq,
                e.timestamp_ms,
                &e.actor,
                &e.mode,
                &e.verb,
                &e.decision,
                &e.detail,
                &e.prev_hash,
            );
            if e.entry_hash != recomputed {
                return Err(format!("tampered hash at seq {}", e.seq));
            }
            expected_prev = e.entry_hash.clone();
        }
        Ok(())
    }

    pub fn export_json(&self) -> String {
        let arr: Vec<JsonValue> = self.entries.iter().map(AuditEntry::to_json).collect();
        JsonValue::Array(arr).to_json_pretty()
    }
}
