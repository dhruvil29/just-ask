pub mod audit;
pub mod clock;
pub mod report;

#[cfg(test)]
mod tests {
    use super::audit::AuditChain;
    use super::clock::{EightClockTiming, TelemetryLogger};

    #[test]
    fn audit_chain_detects_any_tampering() {
        let mut chain = AuditChain::new();
        chain.append(100, "just-ask", "background", "el_press", "ALLOW", "pressed Search");
        chain.append(
            200,
            "just-ask",
            "drive",
            "type",
            "DENY",
            "blocked curl | sh with sk-secret1234567890abcdef",
        );
        assert!(chain.verify_chain().is_ok());
        assert!(!chain.entries()[1].detail.contains("sk-secret"));

        // Tamper with a historical decision -> verification MUST fail
        chain.entries_mut()[0].decision = "TAMPERED".into();
        assert!(chain.verify_chain().is_err());
    }

    #[test]
    fn telemetry_formats_8clock_replay_table() {
        let mut log = TelemetryLogger::in_memory();
        log.record_step(
            1,
            "Tier-0",
            "gu",
            "scroll",
            true,
            &EightClockTiming {
                endpoint_us: 110_000,
                asr_us: 45_000,
                capture_ax_us: 500,
                pi_scan_us: 100,
                plan_us: 200,
                safety_us: 50,
                act_us: 1500,
                verify_us: 400,
            },
            "નીચે સ્क्रોલ",
        );
        let table = log.format_replay_table();
        assert!(table.contains("Tier-0"));
        assert!(table.contains("scroll"));
    }
}
