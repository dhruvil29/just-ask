pub mod backend;
pub mod cursor_hud;
pub mod native;
pub mod native_backend;
pub mod sim;
pub mod verifier;

#[cfg(test)]
mod tests {
    use just_ask_core::commands::{Action, ExecutionMode, Platform};
    use just_ask_core::ui_graph::ToggleState;

    use super::backend::{ActionResult, HardwareProfile, OsBackend};
    use super::sim::SimDesktop;
    use super::verifier::verify_post_action;

    #[test]
    fn sim_desktop_verifies_directory_search_and_toggle_enable_flow() {
        let mut sim = SimDesktop::directory_fixture(Platform::Windows);

        let before = sim.snapshot_ui_graph();
        let res = sim.execute_action(&Action::ElType { id: 1, text: "Jev".into() }, ExecutionMode::Background);
        assert!(matches!(res, ActionResult::Applied { .. }));
        let after = sim.snapshot_ui_graph();
        assert!(verify_post_action(&Action::ElType { id: 1, text: "Jev".into() }, &before, &after).verified);

        let before2 = after;
        let res2 = sim.execute_action(&Action::ElPress { id: 2 }, ExecutionMode::Background);
        assert!(matches!(res2, ActionResult::Applied { .. }));
        let after2 = sim.snapshot_ui_graph();
        assert!(verify_post_action(&Action::ElPress { id: 2 }, &before2, &after2).verified);
        assert_eq!(after2.find_by_id(3).unwrap().value, "Results for Jev");

        // Toggle Dark Mode ON -> verifies explicit ToggleState::On AND enables Apply button (#5)
        let before3 = after2;
        sim.execute_action(&Action::ElToggle { id: 4, desired: true }, ExecutionMode::Background);
        let after3 = sim.snapshot_ui_graph();
        assert!(verify_post_action(&Action::ElToggle { id: 4, desired: true }, &before3, &after3).verified);
        assert_eq!(after3.find_by_id(4).unwrap().toggle_state, Some(ToggleState::On));
        assert!(after3.find_by_id(5).unwrap().enabled);
    }

    #[test]
    fn hardware_profiler_detects_local_tier() {
        let hw = HardwareProfile::detect();
        assert!(hw.cpu_cores >= 1);
        assert!(hw.total_ram_mb >= 512);
    }

    #[test]
    fn native_os_backend_parses_ppm_and_enforces_dry_run_and_guide() {
        use super::native_backend::NativeOsBackend;

        let mut ppm = b"P6\n2 2\n255\n".to_vec();
        ppm.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]);
        let fb = NativeOsBackend::parse_ppm_p6(&ppm, 100, 1).expect("valid P6 PPM");
        assert_eq!(fb.width, 2);
        assert_eq!(fb.height, 2);
        assert_eq!(&fb.rgb[0..3], &[255, 0, 0]);

        let mut native = NativeOsBackend::new();
        let snap = native.snapshot_ui_graph();
        assert!(!snap.app_name.is_empty());

        let dry = native.execute_action(
            &Action::OpenTarget { target: "Chrome".into() },
            ExecutionMode::DryRun,
        );
        assert!(matches!(dry, ActionResult::DryRunPlanned { .. }));

        let guide_blocked = native.execute_action(
            &Action::Click { x: 10, y: 10, right: false },
            ExecutionMode::Guide,
        );
        assert!(matches!(guide_blocked, ActionResult::Refused { .. }));
    }
}
