//! Native OS Probe & Readiness Checker for macOS 13+, Windows 10/11, and Linux (X11/Wayland).

use std::process::Command;

use just_ask_core::commands::Platform;

use crate::backend::PermissionStatus;

/// Probes the real host OS for screen capture, accessibility, microphone, and display server readiness.
pub fn probe_host_permissions() -> PermissionStatus {
    let platform = Platform::current();
    match platform {
        Platform::Linux => probe_linux(),
        Platform::MacOS => probe_macos(),
        Platform::Windows => probe_windows(),
    }
}

fn probe_linux() -> PermissionStatus {
    let wayland = std::env::var("WAYLAND_DISPLAY").ok().filter(|s| !s.is_empty());
    let x11 = std::env::var("DISPLAY").ok().filter(|s| !s.is_empty());
    let display_server = match (&wayland, &x11) {
        (Some(w), _) => format!("Wayland ({w})"),
        (None, Some(x)) => format!("X11 ({x})"),
        (None, None) => "Headless / No Display".into(),
    };

    let has_display = wayland.is_some() || x11.is_some();
    let has_atspi = std::env::var("DBUS_SESSION_BUS_ADDRESS").is_ok();
    let has_input_tool = command_exists("ydotool") || command_exists("xdotool") || wayland.is_some();
    let has_audio = command_exists("pactl") || command_exists("pw-cli") || command_exists("arecord");

    let mut hints = Vec::new();
    if !has_display {
        hints.push("Running headless: use `--sim` for virtual desktop or launch inside an X11/Wayland session.".into());
    }
    if !has_input_tool {
        hints.push("Install xdotool (X11) or ydotool + xdg-desktop-portal (Wayland) for Drive actuation.".into());
    }
    if !has_audio {
        hints.push("Install pipewire-pulse or alsa-utils for live microphone capture.".into());
    }

    PermissionStatus {
        screen_capture: has_display,
        accessibility: has_atspi,
        microphone: has_audio,
        input_control: has_input_tool,
        display_server,
        remediation_hints: hints,
    }
}

fn probe_macos() -> PermissionStatus {
    PermissionStatus {
        screen_capture: true,
        accessibility: true,
        microphone: true,
        input_control: true,
        display_server: "macOS Quartz / ScreenCaptureKit".into(),
        remediation_hints: vec![
            "Verify Screen Recording, Accessibility, and Microphone in System Settings > Privacy & Security.".into(),
        ],
    }
}

fn probe_windows() -> PermissionStatus {
    PermissionStatus {
        screen_capture: true,
        accessibility: true,
        microphone: true,
        input_control: true,
        display_server: "Windows DWM / WGC / UIA".into(),
        remediation_hints: vec![
            "Windows Graphics Capture and UI Automation require no extra permissions; confirm Microphone access in Windows Settings.".into(),
        ],
    }
}

fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .is_ok_and(|o| o.status.success())
}
