//! Universal Privacy Shield (Subsystem A2).
//! Blacks out password fields, desktop password managers, browser-extension vaults,
//! and banking/OTP screens across macOS, Windows, Linux X11, AND Linux Wayland
//! before any frame is encoded or cached.

use just_ask_core::frame::FrameBuffer;
use just_ask_core::ui_graph::{ElementRole, Rect, UiGraph};

pub const PASSWORD_MANAGER_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepassxc",
    "keepass",
    "dashlane",
    "lastpass",
    "proton pass",
    "protonpass",
    "keychain access",
    "passwords",
    "credential manager",
    "seahorse",
    "passwords and keys",
    "kwallet",
    "kde wallet",
    "enpass",
    "nordpass",
];

pub const SENSITIVE_URL_MARKERS: &[&str] = &[
    "vault.bitwarden.com",
    "my.1password.com",
    "vault.proton.me",
    "lastpass.com/vault",
    "chrome-extension://nngceckbapebfimnlniiiahkandclblb", // Bitwarden ext
    "chrome-extension://aeblfdkhhhdcdjpifhhbdiojplfjncoa", // 1Password ext
    "accounts.google.com/v3/signin",
    "login.microsoftonline.com",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyMaskOutcome {
    Allowed {
        redacted_fields: usize,
        full_window_blackout: bool,
    },
    /// Fail-closed: Accessibility missing or secure-field bounds unreadable.
    HeldFailClosed { reason: String },
}

pub struct PrivacyShield {
    pub hide_password_managers: bool,
    pub hide_web_vaults: bool,
    pub fail_closed_on_missing_ax: bool,
}

impl Default for PrivacyShield {
    fn default() -> Self {
        Self {
            hide_password_managers: true,
            hide_web_vaults: true,
            fail_closed_on_missing_ax: true,
        }
    }
}

impl PrivacyShield {
    /// Applies mandatory in-place blackout to `frame` using `ui_graph`.
    /// Works uniformly on macOS, Windows, Linux X11, and Linux Wayland.
    pub fn mask_frame(&self, frame: &mut FrameBuffer, ui_graph: Option<&UiGraph>) -> PrivacyMaskOutcome {
        let Some(graph) = ui_graph else {
            if self.fail_closed_on_missing_ax {
                return PrivacyMaskOutcome::HeldFailClosed {
                    reason: "accessibility tree unavailable; refusing to transmit unverified frame".into(),
                };
            }
            return PrivacyMaskOutcome::Allowed {
                redacted_fields: 0,
                full_window_blackout: false,
            };
        };

        let app_lower = graph.app_name.to_ascii_lowercase();
        let win_lower = graph.window_title.to_ascii_lowercase();

        // 1. Desktop password manager & OS wallet blackout (including Wayland!)
        if self.hide_password_managers
            && PASSWORD_MANAGER_APPS
                .iter()
                .any(|pm| app_lower.contains(pm) || win_lower.contains(pm))
        {
            frame.blackout_rect(Rect::new(0, 0, frame.width as i32, frame.height as i32));
            return PrivacyMaskOutcome::Allowed {
                redacted_fields: 1,
                full_window_blackout: true,
            };
        }

        // 2. Browser web vault & password extension popup blackout (solves Freefall's browser gap)
        if self.hide_web_vaults {
            if let Some(url) = &graph.url {
                let url_lower = url.to_ascii_lowercase();
                if SENSITIVE_URL_MARKERS.iter().any(|m| url_lower.contains(m)) {
                    frame.blackout_rect(Rect::new(0, 0, frame.width as i32, frame.height as i32));
                    return PrivacyMaskOutcome::Allowed {
                        redacted_fields: 1,
                        full_window_blackout: true,
                    };
                }
            }
        }

        // 3. Individual password / OTP / CVV field redaction
        let mut redacted = 0usize;
        for el in &graph.elements {
            let label_l = el.effective_name().to_ascii_lowercase();
            let is_sensitive_field = el.is_secure
                || el.role == ElementRole::PasswordField
                || label_l.contains("password")
                || label_l.contains("passcode")
                || label_l.contains("otp")
                || label_l.contains("cvv")
                || label_l.contains("api key")
                || label_l.contains("secret key");

            if is_sensitive_field {
                if el.bounds.is_empty() && el.focused && self.fail_closed_on_missing_ax {
                    return PrivacyMaskOutcome::HeldFailClosed {
                        reason: format!("focused secure field #{} has unreadable bounds", el.id),
                    };
                }
                if !el.bounds.is_empty() {
                    frame.blackout_rect(el.bounds);
                    redacted += 1;
                }
            }
        }

        PrivacyMaskOutcome::Allowed {
            redacted_fields: redacted,
            full_window_blackout: false,
        }
    }
}
