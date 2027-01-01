//! 8-Clock Precision Telemetry Logger (Subsystem G1) & Replay Formatter.
//! Records endpointing, ASR, capture/AX, prompt-injection scan, planning, safety gate,
//! actuation, and post-action verification timings to local owner-only (0o600) JSONL.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use just_ask_core::json::JsonValue;
use just_ask_safety::policy::redact_secrets;

#[derive(Debug, Clone, Default)]
pub struct EightClockTiming {
    pub endpoint_us: u64,
    pub asr_us: u64,
    pub capture_ax_us: u64,
    pub pi_scan_us: u64,
    pub plan_us: u64,
    pub safety_us: u64,
    pub act_us: u64,
    pub verify_us: u64,
}

impl EightClockTiming {
    pub fn total_us(&self) -> u64 {
        self.endpoint_us
            + self.asr_us
            + self.capture_ax_us
            + self.pi_scan_us
            + self.plan_us
            + self.safety_us
            + self.act_us
            + self.verify_us
    }

    pub fn total_ms(&self) -> f64 {
        self.total_us() as f64 / 1000.0
    }

    pub fn to_json(&self) -> JsonValue {
        let mut obj = JsonValue::object();
        obj.insert("endpoint_ms", self.endpoint_us as f64 / 1000.0);
        obj.insert("asr_ms", self.asr_us as f64 / 1000.0);
        obj.insert("capture_ax_ms", self.capture_ax_us as f64 / 1000.0);
        obj.insert("pi_scan_ms", self.pi_scan_us as f64 / 1000.0);
        obj.insert("plan_ms", self.plan_us as f64 / 1000.0);
        obj.insert("safety_ms", self.safety_us as f64 / 1000.0);
        obj.insert("act_ms", self.act_us as f64 / 1000.0);
        obj.insert("verify_ms", self.verify_us as f64 / 1000.0);
        obj.insert("total_ms", self.total_ms());
        obj
    }
}

pub struct TelemetryLogger {
    path: Option<PathBuf>,
    events: Vec<JsonValue>,
}

impl TelemetryLogger {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            events: Vec::new(),
        }
    }

    pub fn to_file(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let p = path.as_ref().to_path_buf();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&p)?;
        }
        #[cfg(not(unix))]
        {
            let _ = OpenOptions::new().create(true).append(true).open(&p)?;
        }
        Ok(Self {
            path: Some(p),
            events: Vec::new(),
        })
    }

    pub fn record_step(
        &mut self,
        step_id: u32,
        tier: &str,
        lang: &str,
        verb: &str,
        verified: bool,
        timing: &EightClockTiming,
        note: &str,
    ) {
        let mut rec = JsonValue::object();
        rec.insert("step", step_id as u64);
        rec.insert("tier", tier);
        rec.insert("lang", lang);
        rec.insert("verb", verb);
        rec.insert("verified", verified);
        rec.insert("note", redact_secrets(note));
        rec.insert("clocks", timing.to_json());

        if let Some(p) = &self.path {
            if let Ok(mut fh) = OpenOptions::new().create(true).append(true).open(p) {
                let _ = writeln!(fh, "{}", rec.to_json_string());
            }
        }
        self.events.push(rec);
    }

    pub fn events(&self) -> &[JsonValue] {
        &self.events
    }

    pub fn format_replay_table(&self) -> String {
        let mut out = String::from(
            "Step | Tier   | Lang | Verb       | OK  | Endpt  | Plan   | Safety | Act    | Verify | Total(ms)\n\
             -----+--------+------+------------+-----+--------+--------+--------+--------+--------+----------\n",
        );
        for ev in &self.events {
            let step = ev.get("step").and_then(JsonValue::as_i64).unwrap_or(0);
            let tier = ev.get("tier").and_then(JsonValue::as_str).unwrap_or("-");
            let lang = ev.get("lang").and_then(JsonValue::as_str).unwrap_or("-");
            let verb = ev.get("verb").and_then(JsonValue::as_str).unwrap_or("-");
            let ok = ev.get("verified").and_then(JsonValue::as_bool).unwrap_or(false);
            let clocks = ev.get("clocks");
            let get_ms = |k: &str| {
                clocks
                    .and_then(|c| c.get(k))
                    .and_then(JsonValue::as_f64)
                    .unwrap_or(0.0)
            };
            out.push_str(&format!(
                "{step:>4} | {tier:<6} | {lang:<4} | {verb:<10} | {:<3} | {:>6.2} | {:>6.2} | {:>6.2} | {:>6.2} | {:>6.2} | {:>9.2}\n",
                if ok { "YES" } else { "NO" },
                get_ms("endpoint_ms"),
                get_ms("plan_ms"),
                get_ms("safety_ms"),
                get_ms("act_ms"),
                get_ms("verify_ms"),
                get_ms("total_ms"),
            ));
        }
        out
    }
}
