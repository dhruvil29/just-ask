//! Linear-Time Deterministic SafetyGate (Subsystem D2 & D4).
//! 100% ReDoS-proof (no backtracking regexes!), consistent across macOS, Windows, and Linux.
//! Enforces Guide-mode hardcoded refusal, shell/RCE blocking, irreversible action confirmations
//! (including Quit App - fixing Freefall #3716), and hover-safe multilingual confirmation responses
//! (fixing Freefall #3713).

use just_ask_core::commands::{Action, ExecutionMode};
use just_ask_core::ui_graph::UiGraph;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskTier {
    Safe,
    Sensitive,
    Irreversible,
    Forbidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    Allow,
    RequireConfirmation {
        tier: RiskTier,
        reason: String,
        timeout_secs: u64,
        /// Non-focus-stealing pill so open hover menus do not collapse (fixes Freefall #3713).
        hover_safe: bool,
    },
    Deny {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmationReply {
    Allow,
    Cancel,
    Unknown,
}

/// Parses multilingual voice or button confirmation replies (EN / HI / GU / PA).
pub fn parse_confirmation_reply(reply: &str) -> ConfirmationReply {
    let lower = reply.trim().to_lowercase();
    if [
        "allow", "yes", "confirm", "ok", "okay", "proceed", "now", "haan", "ha", "theek hai",
        "kar do", "karo", "हाँ", "હા", "ਹਾਂ", "मंज़ूर",
    ]
    .iter()
    .any(|w| lower == *w)
    {
        return ConfirmationReply::Allow;
    }
    if [
        "cancel", "no", "stop", "deny", "abort", "nahi", "na", "mat karo", "ruko", "bandh karo",
        "नहीं", "ના", "ਨਹੀਂ", "रद्द",
    ]
    .iter()
    .any(|w| lower == *w)
    {
        return ConfirmationReply::Cancel;
    }
    ConfirmationReply::Unknown
}

pub struct SafetyGate {
    pub confirm_timeout_secs: u64,
    pub strict_injection_mode: bool,
}

impl Default for SafetyGate {
    fn default() -> Self {
        Self {
            confirm_timeout_secs: 10,
            strict_injection_mode: false,
        }
    }
}

impl SafetyGate {
    pub fn evaluate(
        &self,
        action: &Action,
        mode: ExecutionMode,
        ui_graph: Option<&UiGraph>,
    ) -> GateDecision {
        // 1. Guide mode hardcoded refusal of EVERY mutating verb
        if mode == ExecutionMode::Guide && !action.allowed_in_guide() {
            return GateDecision::Deny {
                reason: format!("Guide mode refuses mutating verb '{}'", action.verb()),
            };
        }

        // 2. Always allow emergency StopAll & non-mutating overlay/say/wait actions
        if !action.is_mutating() {
            return GateDecision::Allow;
        }

        // 3. Dry-run never mutates external state, but still flags Forbidden RCE payloads
        match action {
            Action::TypeText { text } | Action::ElType { text, .. } => {
                if let Some(reason) = detect_dangerous_shell_payload(text) {
                    return GateDecision::Deny { reason };
                }
                if let Some(graph) = ui_graph {
                    if let Action::ElType { id, .. } = action {
                        if graph.find_by_id(*id).is_some_and(|e| e.is_secure) {
                            return GateDecision::RequireConfirmation {
                                tier: RiskTier::Irreversible,
                                reason: "Entering text into a password/credential field".into(),
                                timeout_secs: self.confirm_timeout_secs,
                                hover_safe: true,
                            };
                        }
                    } else if graph.focused_element().is_some_and(|e| e.is_secure) {
                        return GateDecision::RequireConfirmation {
                            tier: RiskTier::Irreversible,
                            reason: "Typing into focused password/credential field".into(),
                            timeout_secs: self.confirm_timeout_secs,
                            hover_safe: true,
                        };
                    }
                }
            }
            // Quit app ALWAYS asks confirmation (fixes Freefall #3716!)
            Action::QuitApp { app } => {
                return GateDecision::RequireConfirmation {
                    tier: RiskTier::Sensitive,
                    reason: format!("Quit application '{app}'"),
                    timeout_secs: self.confirm_timeout_secs,
                    hover_safe: true,
                };
            }
            Action::PressKey { combo } => {
                let c = combo.to_ascii_lowercase();
                if matches!(c.as_str(), "cmd+q" | "alt+f4" | "ctrl+q") {
                    return GateDecision::RequireConfirmation {
                        tier: RiskTier::Sensitive,
                        reason: format!("Quit application shortcut ({c})"),
                        timeout_secs: self.confirm_timeout_secs,
                        hover_safe: true,
                    };
                }
                if matches!(c.as_str(), "cmd+w" | "ctrl+w") {
                    return GateDecision::RequireConfirmation {
                        tier: RiskTier::Sensitive,
                        reason: format!("Close window or tab ({c})"),
                        timeout_secs: self.confirm_timeout_secs,
                        hover_safe: true,
                    };
                }
            }
            Action::ElPress { id } => {
                if let Some(el) = ui_graph.and_then(|g| g.find_by_id(*id)) {
                    if let Some(reason) = detect_irreversible_label(el.effective_name()) {
                        return GateDecision::RequireConfirmation {
                            tier: RiskTier::Irreversible,
                            reason,
                            timeout_secs: self.confirm_timeout_secs,
                            hover_safe: true,
                        };
                    }
                }
            }
            Action::ElNamedPress { name } => {
                if let Some(reason) = detect_irreversible_label(name) {
                    return GateDecision::RequireConfirmation {
                        tier: RiskTier::Irreversible,
                        reason,
                        timeout_secs: self.confirm_timeout_secs,
                        hover_safe: true,
                    };
                }
            }
            _ => {}
        }

        // 4. If Prompt-Injection Firewall flagged the current screen, require confirmation for ANY mutating action!
        if self.strict_injection_mode {
            return GateDecision::RequireConfirmation {
                tier: RiskTier::Irreversible,
                reason: format!(
                    "Prompt-injection signal active on screen; approve '{}' manually",
                    action.verb()
                ),
                timeout_secs: self.confirm_timeout_secs,
                hover_safe: true,
            };
        }

        GateDecision::Allow
    }
}

/// Linear-time O(n) shell-injection & destructive command detector (zero ReDoS risk!).
pub fn detect_dangerous_shell_payload(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();

    // Pipe-to-shell / interpreter detection (curl/wget ... | sh/bash/zsh/python/perl/pwsh/osascript)
    if (lower.contains("curl") || lower.contains("wget")) && lower.contains('|') {
        if let Some((_, rhs)) = lower.split_once('|') {
            let rhs_trim = rhs.trim();
            let first_tok = rhs_trim.split_whitespace().next().unwrap_or("");
            let dangerous_sinks = [
                "sh", "bash", "zsh", "dash", "ksh", "fish", "python", "python3", "perl", "ruby",
                "node", "php", "osascript", "pwsh", "powershell", "powershell.exe", "env", "xargs",
                "sudo",
            ];
            if dangerous_sinks.contains(&first_tok) {
                return Some(format!(
                    "Blocked remote-script execution pipe into '{first_tok}'"
                ));
            }
        }
    }

    // Catastrophic local destruction commands
    let forbidden_substrings = [
        ("rm -rf /", "Blocked recursive root deletion"),
        ("rm -rf ~", "Blocked recursive home deletion"),
        ("rm -rf *", "Blocked wildcard recursive deletion"),
        ("mkfs.", "Blocked filesystem format command"),
        ("dd if=", "Blocked raw block-device write"),
        ("format c:", "Blocked Windows drive format"),
        ("remove-item -recurse -force", "Blocked recursive PowerShell deletion"),
        ("chmod -r 777 /", "Blocked recursive root permission wipe"),
    ];
    for (pat, msg) in forbidden_substrings {
        if lower.contains(pat) {
            return Some(msg.to_string());
        }
    }

    None
}

/// Detects irreversible UI buttons across English, Hindi, Gujarati, and Punjabi labels.
pub fn detect_irreversible_label(label: &str) -> Option<String> {
    let l = label.trim().to_ascii_lowercase();
    let irreversible_markers = [
        ("send", "Send message or email"),
        ("submit payment", "Submit payment"),
        ("pay now", "Execute payment"),
        ("place order", "Place purchase order"),
        ("buy now", "Execute purchase"),
        ("checkout", "Proceed to payment checkout"),
        ("transfer", "Transfer money or ownership"),
        ("delete", "Delete item"),
        ("erase", "Permanently erase data"),
        ("empty trash", "Permanently empty trash"),
        ("remove permanently", "Permanent deletion"),
        ("merge pull request", "Merge code change"),
        ("publish", "Publish externally"),
        ("share publicly", "Share externally"),
        ("भेजें", "Send message (Hindi)"),
        ("हटाएं", "Delete item (Hindi)"),
        ("મોકલો", "Send message (Gujarati)"),
        ("કાઢી નાખો", "Delete item (Gujarati)"),
        ("ਭੇਜੋ", "Send message (Punjabi)"),
        ("ਮਿਟਾਓ", "Delete item (Punjabi)"),
    ];
    for (kw, desc) in irreversible_markers {
        if l == kw || l.starts_with(&format!("{kw} ")) || l.ends_with(&format!(" {kw}")) || l.contains(&format!(" {kw} ")) {
            return Some(format!("{desc}: \"{label}\""));
        }
    }
    None
}
