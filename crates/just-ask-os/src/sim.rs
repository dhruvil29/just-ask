//! Deterministic Virtual Desktop Simulator (`SimDesktop`) for cross-OS E2E tests,
//! Freefall-parity speed benchmarks, and Skydive-Arena real-time world-clock evaluation.

use just_ask_core::commands::{Action, ExecutionMode, Platform, ScrollDirection};
use just_ask_core::frame::{AudioCue, FrameBuffer};
use just_ask_core::ui_graph::{ElementRole, Rect, ToggleState, UiElement, UiGraph};

use crate::backend::{ActionResult, OsBackend, PermissionStatus};

pub struct SimDesktop {
    platform: Platform,
    clock_ms: u64,
    frame_seq: u64,
    pub graph: UiGraph,
    pub scroll_offset: i32,
    pub active_tab: usize,
    pub tab_count: usize,
    pub busy_banner: bool,
    pub hover_menu_open: bool,
    pub overlay_drawings: Vec<String>,
    pub audio_cues: Vec<AudioCue>,
    pub executed_log: Vec<String>,
}

impl SimDesktop {
    /// Directory fixture app matching Freefall's `FixtureApp` benchmark (`type #1 "Jev"`, `press #2`).
    pub fn directory_fixture(platform: Platform) -> Self {
        let mut search = UiElement::new(1, ElementRole::SearchField, "Search", Rect::new(40, 40, 260, 32));
        search.placeholder = "Search contacts...".into();
        let btn = UiElement::new(2, ElementRole::Button, "Search", Rect::new(310, 40, 80, 32));
        let status = UiElement::new(3, ElementRole::StaticText, "Status", Rect::new(40, 100, 350, 28));
        let mut dark = UiElement::new(4, ElementRole::ToggleSwitch, "Dark Mode", Rect::new(40, 150, 60, 24));
        dark.toggle_state = Some(ToggleState::Off);
        let mut apply = UiElement::new(5, ElementRole::Button, "Apply", Rect::new(120, 150, 80, 28));
        apply.enabled = false;
        let send = UiElement::new(6, ElementRole::Button, "Send", Rect::new(220, 150, 80, 28));

        Self {
            platform,
            clock_ms: 1000,
            frame_seq: 0,
            graph: UiGraph {
                app_name: "Directory".into(),
                process_id: 4242,
                process_start_ns: 99_001,
                window_title: "Directory — Contacts".into(),
                url: None,
                is_browser: false,
                elements: vec![search, btn, status, dark, apply, send],
                timestamp_ms: 1000,
            },
            scroll_offset: 0,
            active_tab: 0,
            tab_count: 1,
            busy_banner: false,
            hover_menu_open: false,
            overlay_drawings: Vec::new(),
            audio_cues: Vec::new(),
            executed_log: Vec::new(),
        }
    }

    /// Browser fixture with distinct AddressBar vs EmailField (tests Freefall #3730 fix).
    pub fn browser_fixture(platform: Platform) -> Self {
        let addr = UiElement::new(1, ElementRole::AddressBar, "Address bar", Rect::new(80, 16, 520, 28));
        let email = UiElement::new(2, ElementRole::EmailField, "Email address", Rect::new(80, 120, 260, 30));
        let pwd = UiElement::new(3, ElementRole::PasswordField, "Password", Rect::new(80, 165, 260, 30));
        let sign_in = UiElement::new(4, ElementRole::Button, "Sign In", Rect::new(80, 210, 100, 32));
        let search_btn = UiElement::new(5, ElementRole::Button, "Search", Rect::new(610, 16, 70, 28));

        Self {
            platform,
            clock_ms: 1000,
            frame_seq: 0,
            graph: UiGraph {
                app_name: "Chrome".into(),
                process_id: 8888,
                process_start_ns: 12_345,
                window_title: "Chrome — Portal".into(),
                url: Some("https://portal.example.org/home".into()),
                is_browser: true,
                elements: vec![addr, email, pwd, sign_in, search_btn],
                timestamp_ms: 1000,
            },
            scroll_offset: 0,
            active_tab: 0,
            tab_count: 2,
            busy_banner: false,
            hover_menu_open: false,
            overlay_drawings: Vec::new(),
            audio_cues: Vec::new(),
            executed_log: Vec::new(),
        }
    }

    pub fn inject_audio_cue(&mut self, source: impl Into<String>, label: impl Into<String>) {
        self.audio_cues.push(AudioCue {
            timestamp_ms: self.clock_ms,
            source: source.into(),
            transcript_or_label: label.into(),
            rms_db: -14.0,
        });
    }

    pub fn advance_clock(&mut self, delta_ms: u64) {
        self.clock_ms += delta_ms;
        self.graph.timestamp_ms = self.clock_ms;
    }
}

impl OsBackend for SimDesktop {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn capture_frame(&mut self) -> FrameBuffer {
        self.frame_seq += 1;
        let mut fb = FrameBuffer::blank(640, 360, self.clock_ms, self.frame_seq);
        fb.fill_rect(Rect::new(0, 0, 640, 360), [245, 247, 250]);
        for el in &self.graph.elements {
            let color = if el.is_secure {
                [255, 220, 220]
            } else if el.focused {
                [180, 210, 255]
            } else {
                [220, 225, 232]
            };
            fb.fill_rect(el.bounds, color);
        }
        if self.busy_banner {
            let c = ((self.frame_seq * 47) % 255) as u8;
            fb.fill_rect(Rect::new(0, 0, 80, 22), [c, 90, 200u8.wrapping_sub(c)]);
        }
        fb
    }

    fn snapshot_ui_graph(&self) -> UiGraph {
        self.graph.clone()
    }

    fn recent_audio_cues(&self, since_ms: u64) -> Vec<AudioCue> {
        self.audio_cues
            .iter()
            .filter(|c| c.timestamp_ms >= since_ms)
            .cloned()
            .collect()
    }

    fn execute_action(&mut self, action: &Action, mode: ExecutionMode) -> ActionResult {
        if mode == ExecutionMode::Guide && !action.allowed_in_guide() {
            return ActionResult::Refused {
                reason: format!("Guide mode refuses {}", action.verb()),
            };
        }
        if mode == ExecutionMode::DryRun && action.is_mutating() {
            return ActionResult::DryRunPlanned {
                detail: format!("dry-run planned: {}", action.verb()),
            };
        }

        self.clock_ms += 2; // Simulates ultra-fast local native actuation (< 2 ms)
        self.graph.timestamp_ms = self.clock_ms;

        match action {
            Action::Scroll { direction, amount } => {
                match direction {
                    ScrollDirection::Down => self.scroll_offset += amount,
                    ScrollDirection::Up => self.scroll_offset = (self.scroll_offset - amount).max(0),
                    _ => {}
                }
                self.executed_log.push(format!("scroll {:?} {}", direction, amount));
                ActionResult::Applied {
                    detail: format!("scroll_offset={}", self.scroll_offset),
                }
            }
            Action::ElType { id, text } => {
                let mut found = false;
                for el in &mut self.graph.elements {
                    el.focused = el.id == *id;
                    if el.id == *id {
                        el.value = text.clone();
                        found = true;
                    }
                }
                if found {
                    self.executed_log.push(format!("type #{id}"));
                    ActionResult::Applied {
                        detail: format!("typed into #{id}"),
                    }
                } else {
                    ActionResult::Refused {
                        reason: format!("element #{id} not found"),
                    }
                }
            }
            Action::ElPress { id } => {
                let Some(el_clone) = self.graph.find_by_id(*id).cloned() else {
                    return ActionResult::Refused {
                        reason: format!("element #{id} not found"),
                    };
                };
                if !el_clone.enabled {
                    return ActionResult::Refused {
                        reason: format!("element #{id} is disabled"),
                    };
                }
                for el in &mut self.graph.elements {
                    el.focused = el.id == *id;
                }
                if el_clone.label.eq_ignore_ascii_case("Search") {
                    let query = self
                        .graph
                        .find_by_id(1)
                        .map(|e| e.value.clone())
                        .unwrap_or_default();
                    if let Some(status) = self.graph.find_by_id_mut(3) {
                        status.value = format!("Results for {query}");
                    }
                }
                self.executed_log.push(format!("press #{id}"));
                ActionResult::Applied {
                    detail: format!("pressed #{id} ({})", el_clone.label),
                }
            }
            Action::ElNamedPress { name } => {
                if let Some((el, _)) = self.graph.resolve_target(name, None) {
                    let id = el.id;
                    return self.execute_action(&Action::ElPress { id }, mode);
                }
                ActionResult::Refused {
                    reason: format!("no enabled element matching '{name}'"),
                }
            }
            Action::ElToggle { id, desired } => {
                if let Some(el) = self.graph.find_by_id_mut(*id) {
                    el.toggle_state = Some(if *desired { ToggleState::On } else { ToggleState::Off });
                    // Enable Apply button (#5) whenever Dark Mode (#4) changes
                    if *id == 4 {
                        if let Some(apply) = self.graph.find_by_id_mut(5) {
                            apply.enabled = true;
                        }
                    }
                    self.executed_log.push(format!("toggle #{id} {desired}"));
                    ActionResult::Applied {
                        detail: format!("toggle #{id} set to {desired}"),
                    }
                } else {
                    ActionResult::Refused {
                        reason: format!("toggle #{id} not found"),
                    }
                }
            }
            Action::ElFocus { id } => {
                for el in &mut self.graph.elements {
                    el.focused = el.id == *id;
                }
                ActionResult::Applied {
                    detail: format!("focused #{id}"),
                }
            }
            Action::OpenTarget { target } => {
                self.graph.app_name = target.clone();
                self.graph.window_title = format!("{target} — Active");
                self.graph.is_browser = matches!(
                    target.to_ascii_lowercase().as_str(),
                    "chrome" | "safari" | "firefox" | "edge"
                );
                self.executed_log.push(format!("open {target}"));
                ActionResult::Applied {
                    detail: format!("opened {target}"),
                }
            }
            Action::PressKey { combo } => {
                if combo.ends_with("+t") && self.graph.is_browser {
                    self.tab_count += 1;
                    self.active_tab = self.tab_count - 1;
                }
                self.executed_log.push(format!("press {combo}"));
                ActionResult::Applied {
                    detail: format!("pressed key {combo}"),
                }
            }
            Action::TypeText { text } => {
                if let Some(el) = self.graph.elements.iter_mut().find(|e| e.focused) {
                    el.value.push_str(text);
                }
                self.executed_log.push("type_text".into());
                ActionResult::Applied {
                    detail: "typed text".into(),
                }
            }
            Action::PointEl { id, label } => {
                self.overlay_drawings.push(format!("point #{id}: {label}"));
                ActionResult::OverlayRendered {
                    detail: format!("pointed at #{id}"),
                }
            }
            Action::Circle { x, y, radius, label } => {
                self.overlay_drawings
                    .push(format!("circle({x},{y},r={radius}): {label}"));
                ActionResult::OverlayRendered {
                    detail: "circle rendered".into(),
                }
            }
            Action::ClearOverlay => {
                self.overlay_drawings.clear();
                ActionResult::OverlayRendered {
                    detail: "overlay cleared".into(),
                }
            }
            Action::Say { text } => ActionResult::OverlayRendered {
                detail: format!("said: {text}"),
            },
            Action::Done { summary } => ActionResult::OverlayRendered {
                detail: format!("done: {summary}"),
            },
            _ => ActionResult::Applied {
                detail: format!("executed {}", action.verb()),
            },
        }
    }

    fn check_permissions(&self) -> PermissionStatus {
        PermissionStatus {
            screen_capture: true,
            accessibility: true,
            microphone: true,
            input_control: true,
            display_server: format!("SimDesktop ({})", self.platform.as_str()),
            remediation_hints: Vec::new(),
        }
    }

    fn now_ms(&self) -> u64 {
        self.clock_ms
    }
}
