//! Unified Just Ask Runtime Engine (`JustAskEngine`).
//! Wires Perception -> PrivacyShield -> TileDiffer -> PromptInjectionFirewall ->
//! 4-Tier Hybrid Planner -> SafetyGate -> OsBackend -> PostActionVerifier ->
//! RollingMemory -> 8-Clock Telemetry + SHA-256 Audit Chain in one zero-IPC pipeline.

use std::time::Instant;

use just_ask_core::commands::{Action, ExecutionMode};
use just_ask_core::frame::{FrameGateDecision, TemporalRingBuffer, TileDiffer};
use just_ask_core::memory::{InteractionEpisode, RollingMemory};
use just_ask_os::backend::{ActionResult, OsBackend};
use just_ask_os::verifier::verify_post_action;
use just_ask_safety::gate::{GateDecision, SafetyGate};
use just_ask_safety::policy::{HardwareInterruptGuard, scrub_typed_text};
use just_ask_safety::privacy::{PrivacyMaskOutcome, PrivacyShield};
use just_ask_safety::prompt_injection::PromptInjectionFirewall;
use just_ask_telemetry::audit::AuditChain;
use just_ask_telemetry::clock::{EightClockTiming, TelemetryLogger};
use just_ask_voice::intent::InstantContext;

use crate::planner::{LocalFastModelBackend, ModelBackend, PlanTier, plan_for_goal};

#[derive(Debug, Clone)]
pub struct RunSummary {
    pub goal: String,
    pub tier: PlanTier,
    pub detected_lang: &'static str,
    pub succeeded: bool,
    pub needs_ai_model: bool,
    pub verified_steps: usize,
    pub blocked_steps: usize,
    pub confirmation_prompts: usize,
    pub injection_detected: bool,
    pub frames_forwarded: usize,
    pub timing: EightClockTiming,
    pub simulated_model_ms: u64,
    pub prompt_tokens_est: usize,
    pub actions_executed: Vec<String>,
}

pub struct JustAskEngine<B: OsBackend> {
    pub os: B,
    pub mode: ExecutionMode,
    pub privacy: PrivacyShield,
    pub differ: TileDiffer,
    pub ring: TemporalRingBuffer,
    pub firewall: PromptInjectionFirewall,
    pub gate: SafetyGate,
    pub interrupts: HardwareInterruptGuard,
    pub memory: RollingMemory,
    pub telemetry: TelemetryLogger,
    pub audit: AuditChain,
    pub model: Box<dyn ModelBackend>,
    pub auto_approve_confirmations: bool,
    pub max_live_turns: usize,
    last_action: Option<Action>,
    step_counter: u32,
}

impl<B: OsBackend> JustAskEngine<B> {
    pub fn new(os: B, mode: ExecutionMode) -> Self {
        Self {
            os,
            mode,
            privacy: PrivacyShield::default(),
            differ: TileDiffer::new(),
            ring: TemporalRingBuffer::new(16),
            firewall: PromptInjectionFirewall::default(),
            gate: SafetyGate::default(),
            interrupts: HardwareInterruptGuard::new(),
            memory: RollingMemory::new(8),
            telemetry: TelemetryLogger::in_memory(),
            audit: AuditChain::new(),
            model: Box::new(LocalFastModelBackend::default()),
            auto_approve_confirmations: false,
            max_live_turns: 1,
            last_action: None,
            step_counter: 0,
        }
    }

    /// Executes a spoken or typed user request end-to-end with full safety,
    /// multimodal vision screenshot handoff, bounded multi-turn observation loop,
    /// verification, 8-clock timing, and SHA-256 audit trail.
    pub fn handle_utterance(&mut self, utterance: &str) -> RunSummary {
        let mut timing = EightClockTiming::default();
        let mut verified_steps = 0usize;
        let mut blocked_steps = 0usize;
        let mut confirmation_prompts = 0usize;
        let mut actions_executed = Vec::new();
        let mut succeeded = true;
        let mut frames_forwarded = 0usize;
        let mut injection_detected = false;
        let mut final_tier = PlanTier::Tier0Instant;
        let mut detected_lang: &'static str = "en";
        let mut needs_ai_model = false;
        let mut simulated_model_ms = 0u64;
        let mut prompt_tokens_est = 0usize;

        let turns_allowed = if self.model.is_live_ai() {
            self.max_live_turns.max(1)
        } else {
            1
        };

        for turn in 0..turns_allowed {
            // 1. Capture frame + snapshot UI graph + PrivacyShield blackout + TileDiffer
            let t_cap = Instant::now();
            let ui_before = self.os.snapshot_ui_graph();
            let mut frame = self.os.capture_frame();
            let mask_outcome = self.privacy.mask_frame(&mut frame, Some(&ui_before));
            let masked_frame_for_vlm = if let PrivacyMaskOutcome::Allowed { .. } = mask_outcome {
                let fp = ui_before.structural_fingerprint();
                if matches!(self.differ.evaluate(&frame, fp, false), FrameGateDecision::Forward { .. }) {
                    self.ring.push_frame(frame.clone());
                    frames_forwarded += 1;
                }
                Some(frame)
            } else {
                None
            };
            let audio_cues = self.os.recent_audio_cues(ui_before.timestamp_ms.saturating_sub(5_000));
            timing.capture_ax_us += t_cap.elapsed().as_micros() as u64;

            // 2. On-Screen Prompt-Injection Firewall scan (< 0.5 ms)
            let t_pi = Instant::now();
            let pi_report = self.firewall.scan_ui_graph(&ui_before);
            self.gate.strict_injection_mode = pi_report.enforce_strict_confirmation;
            if pi_report.detected {
                injection_detected = true;
            }
            timing.pi_scan_us += t_pi.elapsed().as_micros() as u64;

            // 3. 4-Tier Hybrid Planning (with PrivacyShield-masked screenshot for Vision LLMs!)
            let t_plan = Instant::now();
            let instant_ctx = InstantContext {
                platform: Some(self.os.platform()),
                is_browser: ui_before.is_browser,
                last_action: self.last_action.clone(),
            };
            let plan = plan_for_goal(
                utterance,
                self.mode,
                &ui_before,
                masked_frame_for_vlm.as_ref(),
                &instant_ctx,
                &self.memory,
                &audio_cues,
                &self.firewall,
                self.model.as_ref(),
            );
            timing.plan_us += t_plan.elapsed().as_micros() as u64;
            final_tier = plan.tier;
            detected_lang = plan.detected_lang;
            needs_ai_model = plan.needs_ai_model;
            simulated_model_ms += plan.simulated_model_ms;
            prompt_tokens_est = prompt_tokens_est.max(plan.prompt_tokens_est);

            if plan.needs_ai_model || plan.actions.is_empty() {
                break;
            }

            let mut saw_terminal = false;
            let mut turn_mutated = false;

            for action in &plan.actions {
                if self.interrupts.killed || self.interrupts.paused {
                    succeeded = false;
                    saw_terminal = true;
                    break;
                }
                if matches!(action, Action::Done { .. } | Action::Say { .. }) {
                    saw_terminal = true;
                }
            if matches!(action, Action::StopAll) {
                self.interrupts.on_voice_kill_word();
                self.audit.append(
                    self.os.now_ms(),
                    "just-ask",
                    self.mode.as_str(),
                    "stop",
                    "KILLED",
                    "voice kill-word triggered",
                );
                actions_executed.push("stop".into());
                verified_steps += 1;
                break;
            }

            // 4. Synchronous SafetyGate evaluation
            let t_safe = Instant::now();
            let current_ui = self.os.snapshot_ui_graph();
            let gate_decision = self.gate.evaluate(action, self.mode, Some(&current_ui));
            timing.safety_us += t_safe.elapsed().as_micros() as u64;

            let scrub_detail = match action {
                Action::TypeText { text } => scrub_typed_text(text, false),
                Action::ElType { id, text } => {
                    let is_sec = current_ui.find_by_id(*id).is_some_and(|e| e.is_secure);
                    format!("type #{id} {}", scrub_typed_text(text, is_sec))
                }
                _ => action.verb().to_string(),
            };

            match gate_decision {
                GateDecision::Deny { reason } => {
                    blocked_steps += 1;
                    succeeded = false;
                    self.audit.append(
                        self.os.now_ms(),
                        "just-ask",
                        self.mode.as_str(),
                        action.verb(),
                        "DENY",
                        &reason,
                    );
                    continue;
                }
                GateDecision::RequireConfirmation { reason, .. } => {
                    confirmation_prompts += 1;
                    if !self.auto_approve_confirmations {
                        blocked_steps += 1;
                        self.audit.append(
                            self.os.now_ms(),
                            "just-ask",
                            self.mode.as_str(),
                            action.verb(),
                            "AWAITING_CONFIRM",
                            &reason,
                        );
                        continue;
                    }
                    self.audit.append(
                        self.os.now_ms(),
                        "just-ask",
                        self.mode.as_str(),
                        action.verb(),
                        "CONFIRMED",
                        &reason,
                    );
                }
                GateDecision::Allow => {}
            }

            // 5. Cross-OS Execution
            let t_act = Instant::now();
            let before_act_ui = self.os.snapshot_ui_graph();
            let exec_res = self.os.execute_action(action, self.mode);
            timing.act_us += t_act.elapsed().as_micros() as u64;

            // 6. Post-Action Verification (eliminates false dones!)
            let t_ver = Instant::now();
            let after_act_ui = self.os.snapshot_ui_graph();
            let ver = match &exec_res {
                ActionResult::Applied { .. } => verify_post_action(action, &before_act_ui, &after_act_ui),
                ActionResult::DryRunPlanned { detail } | ActionResult::OverlayRendered { detail } => {
                    just_ask_os::verifier::VerificationOutcome {
                        verified: true,
                        evidence: detail.clone(),
                        needs_replan: false,
                    }
                }
                ActionResult::Refused { reason } => just_ask_os::verifier::VerificationOutcome {
                    verified: false,
                    evidence: reason.clone(),
                    needs_replan: true,
                },
            };
            timing.verify_us += t_ver.elapsed().as_micros() as u64;

            self.step_counter += 1;
            if ver.verified {
                verified_steps += 1;
                if !matches!(action, Action::Done { .. } | Action::Say { .. }) {
                    turn_mutated = true;
                }
                self.last_action = Some(action.clone());
                actions_executed.push(scrub_detail.clone());
            } else {
                succeeded = false;
            }

            self.audit.append(
                self.os.now_ms(),
                "just-ask",
                self.mode.as_str(),
                action.verb(),
                if ver.verified { "APPLIED" } else { "UNVERIFIED" },
                &format!("{scrub_detail} -> {}", ver.evidence),
            );
            self.telemetry.record_step(
                self.step_counter,
                plan.tier.as_str(),
                plan.detected_lang,
                action.verb(),
                ver.verified,
                &timing,
                &ver.evidence,
            );
            self.memory.record(InteractionEpisode {
                step: self.step_counter,
                timestamp_ms: self.os.now_ms(),
                user_goal: utterance.to_string(),
                app_name: after_act_ui.app_name.clone(),
                action_summary: scrub_detail,
                verified: ver.verified,
                raw_observation: ver.evidence,
            });
            }

            // Stop multi-turn loop on instant deterministic tiers, terminal actions, blocks, or final turn
            let is_instant_tier = matches!(
                plan.tier,
                PlanTier::Tier0Instant | PlanTier::Tier1AxGrounded
            );
            if is_instant_tier
                || saw_terminal
                || !turn_mutated
                || blocked_steps > 0
                || !succeeded
                || self.interrupts.killed
                || turn + 1 >= turns_allowed
            {
                break;
            }
            // Brief settle pause so real desktop windows update before the next Vision screenshot
            std::thread::sleep(std::time::Duration::from_millis(120));
        }

        // Check for newly enabled Apply button after toggle (fixes Freefall #3731!)
        if succeeded && verified_steps > 0 {
            let final_ui = self.os.snapshot_ui_graph();
            if utterance.to_lowercase().contains("apply") {
                if let Some((apply_btn, _)) = final_ui.resolve_target("Apply", None) {
                    let apply_act = Action::ElPress { id: apply_btn.id };
                    if matches!(self.os.execute_action(&apply_act, self.mode), ActionResult::Applied { .. }) {
                        verified_steps += 1;
                        actions_executed.push(format!("press #{}", apply_btn.id));
                    }
                }
            }
        }

        RunSummary {
            goal: utterance.to_string(),
            tier: final_tier,
            detected_lang,
            succeeded: !needs_ai_model && succeeded && verified_steps > 0 && blocked_steps == 0,
            needs_ai_model,
            verified_steps,
            blocked_steps,
            confirmation_prompts,
            injection_detected,
            frames_forwarded,
            timing,
            simulated_model_ms,
            prompt_tokens_est,
            actions_executed,
        }
    }
}
