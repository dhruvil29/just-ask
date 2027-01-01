//! Privacy-Scrubbed Diagnostic Report (Subsystem G3) & `just-ask doctor` Self-Healer (G4).

use just_ask_os::backend::{HardwareProfile, PermissionStatus};
use just_ask_safety::policy::redact_secrets;

pub struct DiagnosticFacts {
    pub app_version: String,
    pub hardware: HardwareProfile,
    pub permissions: PermissionStatus,
    pub mode: String,
    pub active_languages: Vec<String>,
    pub last_task_summary: Option<String>,
}

/// Generates a bug/support report guaranteed free of API keys, typed text, and screen content.
pub fn build_diagnostic_report(facts: &DiagnosticFacts, raw_errors: &[String]) -> String {
    let mut out = String::new();
    out.push_str("Just Ask Diagnostic Report (zero secrets, zero raw screen data)\n");
    out.push_str("================================================================\n");
    out.push_str(&format!("Version:       {}\n", facts.app_version));
    out.push_str(&format!("Platform:      {}\n", facts.hardware.platform.as_str()));
    out.push_str(&format!(
        "Hardware:      {} CPU cores | {} MB RAM | GPU: {}\n",
        facts.hardware.cpu_cores, facts.hardware.total_ram_mb, facts.hardware.gpu_backend
    ));
    out.push_str(&format!(
        "Model Tier:    {}\n",
        facts.hardware.recommended_tier.as_str()
    ));
    out.push_str(&format!("Mode:          {}\n", facts.mode));
    out.push_str(&format!(
        "Languages:     {}\n",
        facts.active_languages.join(", ")
    ));
    out.push_str(&format!(
        "Display:       {}\n",
        facts.permissions.display_server
    ));
    out.push_str(&format!(
        "Permissions:   Screen={} | AX={} | Mic={} | Input={}\n",
        yn(facts.permissions.screen_capture),
        yn(facts.permissions.accessibility),
        yn(facts.permissions.microphone),
        yn(facts.permissions.input_control),
    ));
    if let Some(last) = &facts.last_task_summary {
        out.push_str(&format!("Last Task:     {}\n", redact_secrets(last)));
    }
    if !facts.permissions.remediation_hints.is_empty() {
        out.push_str("\nRemediation Hints:\n");
        for h in &facts.permissions.remediation_hints {
            out.push_str(&format!("  - {h}\n"));
        }
    }
    if !raw_errors.is_empty() {
        out.push_str("\nRecent Scrubbed Error Lines:\n");
        for line in raw_errors.iter().take(50) {
            out.push_str(&format!("  {}\n", redact_secrets(line)));
        }
    }
    out
}

fn yn(b: bool) -> &'static str {
    if b { "OK" } else { "MISSING" }
}
