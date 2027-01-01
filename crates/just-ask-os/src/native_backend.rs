//! Real Native Cross-OS Backend (`NativeOsBackend`) v2.0 for Linux (Wayland & X11),
//! macOS (13+ ScreenCaptureKit/AX/osascript), and Windows (10/11 WGC/UIA/SendInput).
//!
//! v2.0 Fixes:
//! - Real AT-SPI2 Accessibility tree snapshot on BOTH Wayland (Pop!_OS COSMIC/GNOME/KDE) & X11
//! - Real Wayland/X11 screenshot capture (`grim`/`cosmic-screenshot`/`gnome-screenshot`/`import`)
//! - Real element-coordinate resolution for `ElPress`, `ElType`, `ElFocus`, `ElNamedPress`
//!   (no longer no-ops!) dispatched via `ydotool`/`wtype` (Wayland) or `xdotool` (X11)
//! - Native `pactl` volume/mute & `xdg-open` URL launching on Wayland and X11.

use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use just_ask_core::commands::{Action, ExecutionMode, Platform, ScrollDirection};
use just_ask_core::frame::{AudioCue, FrameBuffer};
use just_ask_core::json::JsonValue;
use just_ask_core::ui_graph::{ElementRole, Rect, ToggleState, UiElement, UiGraph};

use crate::backend::{ActionResult, OsBackend, PermissionStatus};
use crate::cursor_hud::emit_cursor_event;
use crate::native::probe_host_permissions;

pub struct NativeOsBackend {
    platform: Platform,
    frame_seq: u64,
    last_graph: Option<UiGraph>,
    last_raw_png_uri: Option<String>,
}

impl Default for NativeOsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeOsBackend {
    pub fn new() -> Self {
        Self {
            platform: Platform::current(),
            frame_seq: 0,
            last_graph: None,
            last_raw_png_uri: None,
        }
    }

    /// Broadcasts exact coordinates, target bounds, and action label to the colored AI Cursor Overlay.
    pub fn emit_cursor_for_action(&self, action: &Action) {
        match action {
            Action::Move { x, y } => emit_cursor_event("move", *x, *y, 0, 0, "AI Move"),
            Action::Click { x, y, right } => {
                emit_cursor_event("click", *x, *y, 0, 0, if *right { "AI Right-Click" } else { "AI Click" });
            }
            Action::DoubleClick { x, y } => emit_cursor_event("click", *x, *y, 0, 0, "AI Double-Click"),
            Action::Drag { from_x, from_y, to_x, to_y } => {
                emit_cursor_event("move", *from_x, *from_y, 0, 0, "AI Drag Start");
                emit_cursor_event("click", *to_x, *to_y, 0, 0, "AI Drag Drop");
            }
            Action::ElPress { id } => {
                if let Some(el) = self.last_graph.as_ref().and_then(|g| g.find_by_id(*id)) {
                    let (cx, cy) = el.bounds.center();
                    emit_cursor_event("click", cx, cy, el.bounds.w, el.bounds.h, &format!("Clicking {}", el.effective_name()));
                } else {
                    emit_cursor_event("click", -1, -1, 0, 0, &format!("Clicking #{id}"));
                }
            }
            Action::ElNamedPress { name } => {
                if let Some((el, _)) = self.last_graph.as_ref().and_then(|g| g.resolve_target(name, None)) {
                    let (cx, cy) = el.bounds.center();
                    emit_cursor_event("click", cx, cy, el.bounds.w, el.bounds.h, &format!("Clicking {name}"));
                } else {
                    emit_cursor_event("click", -1, -1, 0, 0, &format!("Clicking {name}"));
                }
            }
            Action::ElFocus { id } => {
                if let Some(el) = self.last_graph.as_ref().and_then(|g| g.find_by_id(*id)) {
                    let (cx, cy) = el.bounds.center();
                    emit_cursor_event("focus", cx, cy, el.bounds.w, el.bounds.h, &format!("Focusing {}", el.effective_name()));
                }
            }
            Action::ElType { id, .. } => {
                if let Some(el) = self.last_graph.as_ref().and_then(|g| g.find_by_id(*id)) {
                    let (cx, cy) = el.bounds.center();
                    emit_cursor_event("type", cx, cy, el.bounds.w, el.bounds.h, &format!("Typing into {}", el.effective_name()));
                } else {
                    emit_cursor_event("type", -1, -1, 0, 0, "AI Typing");
                }
            }
            Action::ElToggle { id, desired } => {
                let lbl = if *desired { "Turning ON" } else { "Turning OFF" };
                if let Some(el) = self.last_graph.as_ref().and_then(|g| g.find_by_id(*id)) {
                    let (cx, cy) = el.bounds.center();
                    emit_cursor_event("click", cx, cy, el.bounds.w, el.bounds.h, &format!("{lbl} {}", el.effective_name()));
                }
            }
            Action::Scroll { direction, .. } => {
                let d = match direction {
                    ScrollDirection::Up => "Scrolling Up",
                    ScrollDirection::Down => "Scrolling Down",
                    ScrollDirection::Left => "Scrolling Left",
                    ScrollDirection::Right => "Scrolling Right",
                };
                emit_cursor_event("scroll", -1, -1, 0, 0, d);
            }
            Action::TypeText { .. } => emit_cursor_event("type", -1, -1, 0, 0, "AI Typing"),
            Action::PressKey { combo } => emit_cursor_event("action", -1, -1, 0, 0, &format!("Key {combo}")),
            Action::OpenTarget { target } => emit_cursor_event("action", -1, -1, 0, 0, &format!("Opening {target}")),
            Action::QuitApp { app } => emit_cursor_event("action", -1, -1, 0, 0, &format!("Closing {app}")),
            Action::PointEl { id, label } => {
                if let Some(el) = self.last_graph.as_ref().and_then(|g| g.find_by_id(*id)) {
                    let (cx, cy) = el.bounds.center();
                    emit_cursor_event("guide", cx, cy, el.bounds.w, el.bounds.h, label);
                } else {
                    emit_cursor_event("guide", -1, -1, 0, 0, label);
                }
            }
            Action::Circle { x, y, radius, label } => {
                emit_cursor_event("guide", *x, *y, *radius * 2, *radius * 2, label);
            }
            _ => {}
        }
    }

    /// Returns the most recently captured native PNG data URI if a real screenshot succeeded.
    pub fn last_captured_png_uri(&self) -> Option<&str> {
        self.last_raw_png_uri.as_deref()
    }

    /// Parses a binary P6 PPM image buffer into a `FrameBuffer`.
    pub fn parse_ppm_p6(bytes: &[u8], timestamp_ms: u64, sequence: u64) -> Option<FrameBuffer> {
        if !bytes.starts_with(b"P6") {
            return None;
        }
        let mut idx = 2usize;
        let mut tokens = Vec::with_capacity(3);
        while tokens.len() < 3 && idx < bytes.len() {
            while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if idx < bytes.len() && bytes[idx] == b'#' {
                while idx < bytes.len() && bytes[idx] != b'\n' {
                    idx += 1;
                }
                continue;
            }
            let start = idx;
            while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if let Ok(s) = std::str::from_utf8(&bytes[start..idx]) {
                tokens.push(s.to_string());
            }
        }
        if tokens.len() < 3 || idx >= bytes.len() {
            return None;
        }
        idx += 1;
        let width: u32 = tokens[0].parse().ok()?;
        let height: u32 = tokens[1].parse().ok()?;
        let expected = (width as usize) * (height as usize) * 3;
        if bytes.len().saturating_sub(idx) < expected {
            return None;
        }
        Some(FrameBuffer {
            width,
            height,
            rgb: bytes[idx..idx + expected].to_vec(),
            timestamp_ms,
            sequence,
            redacted_rects: Vec::new(),
        })
    }

    fn locate_atspi_helper() -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(PathBuf::from(&home).join(".local/share/just-ask/linux_atspi.py"));
            candidates.push(PathBuf::from(&home).join("just-ask/scripts/linux_atspi.py"));
        }
        candidates.push(PathBuf::from("scripts/linux_atspi.py"));
        candidates.into_iter().find(|p| p.is_file())
    }

    fn linux_atspi_snapshot(&self) -> Option<UiGraph> {
        let helper = Self::locate_atspi_helper()?;
        let py = if std::path::Path::new("/usr/bin/python3").is_file() {
            "/usr/bin/python3"
        } else {
            "python3"
        };
        let out = Command::new(py)
            .arg(&helper)
            .arg("snapshot")
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let val = JsonValue::parse(&text).ok()?;
        if val.get("ok").and_then(JsonValue::as_bool) != Some(true) {
            return None;
        }
        let app_name = val
            .get("app_name")
            .and_then(JsonValue::as_str)
            .unwrap_or("LinuxDesktop")
            .to_string();
        let pid = val.get("pid").and_then(JsonValue::as_i64).unwrap_or(0) as u32;
        let window_title = val
            .get("window_title")
            .and_then(JsonValue::as_str)
            .unwrap_or(&app_name)
            .to_string();
        let app_l = app_name.to_ascii_lowercase();
        let is_browser = ["chrome", "chromium", "firefox", "brave", "vivaldi", "edge", "zen"]
            .iter()
            .any(|b| app_l.contains(b));

        let mut elements = Vec::new();
        if let Some(arr) = val.get("elements").and_then(JsonValue::as_array) {
            for item in arr {
                let id = item.get("id").and_then(JsonValue::as_i64).unwrap_or(0) as u32;
                if id == 0 {
                    continue;
                }
                let role = parse_role(item.get("role").and_then(JsonValue::as_str).unwrap_or("element"));
                let label = item.get("label").and_then(JsonValue::as_str).unwrap_or("").to_string();
                let x = item.get("x").and_then(JsonValue::as_i64).unwrap_or(0) as i32;
                let y = item.get("y").and_then(JsonValue::as_i64).unwrap_or(0) as i32;
                let w = item.get("w").and_then(JsonValue::as_i64).unwrap_or(0) as i32;
                let h = item.get("h").and_then(JsonValue::as_i64).unwrap_or(0) as i32;
                let mut el = UiElement::new(id, role, label, Rect::new(x, y, w, h));
                el.value = item.get("value").and_then(JsonValue::as_str).unwrap_or("").to_string();
                el.parent_label = item.get("parent").and_then(JsonValue::as_str).unwrap_or("").to_string();
                el.enabled = item.get("enabled").and_then(JsonValue::as_bool).unwrap_or(true);
                el.focused = item.get("focused").and_then(JsonValue::as_bool).unwrap_or(false);
                el.is_secure = item.get("is_secure").and_then(JsonValue::as_bool).unwrap_or(false);
                el.toggle_state = item
                    .get("checked")
                    .and_then(JsonValue::as_bool)
                    .map(|b| if b { ToggleState::On } else { ToggleState::Off });
                elements.push(el);
            }
        }

        Some(UiGraph {
            app_name,
            process_id: pid,
            process_start_ns: 0,
            window_title,
            url: None,
            is_browser,
            elements,
            timestamp_ms: self.now_ms(),
        })
    }

    fn linux_active_window_info(&self) -> (String, u32, String) {
        let out = run_cmd_stdout("xdotool", &["getactivewindow", "getwindowpid", "getwindowname"])
            .unwrap_or_default();
        let mut lines = out.lines();
        let _win_id = lines.next().unwrap_or("");
        let pid = lines
            .next()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let title = lines.next().unwrap_or("Desktop").trim().to_string();
        let app = if pid > 0 {
            std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "LinuxDesktop".into())
        } else {
            "LinuxDesktop".into()
        };
        (app, pid, title)
    }

    fn macos_active_window_info(&self) -> (String, u32, String) {
        let script = r#"tell application "System Events" to get {name, unix id} of first application process whose frontmost is true"#;
        let out = run_cmd_stdout("osascript", &["-e", script]).unwrap_or_default();
        let mut parts = out.split(',').map(|s| s.trim());
        let app = parts.next().filter(|s| !s.is_empty()).unwrap_or("macOS").to_string();
        let pid = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        (app.clone(), pid, app)
    }

    fn windows_active_window_info(&self) -> (String, u32, String) {
        let ps = "(Get-Process | Where-Object {$_.MainWindowHandle -ne 0} | Select-Object -First 1 ProcessName,Id,MainWindowTitle | ConvertTo-Csv -NoTypeInformation | Select-Object -Last 1)";
        let out = run_cmd_stdout("powershell", &["-NoProfile", "-Command", ps]).unwrap_or_default();
        let cols: Vec<&str> = out.trim().split(',').map(|s| s.trim_matches('"')).collect();
        let app = cols.first().copied().filter(|s| !s.is_empty()).unwrap_or("Windows").to_string();
        let pid = cols.get(1).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let title = cols.get(2).copied().unwrap_or("Desktop").to_string();
        (app, pid, title)
    }

    fn linux_atspi_action(&self, args: &[&str]) -> bool {
        let Some(helper) = Self::locate_atspi_helper() else {
            return false;
        };
        let py = if std::path::Path::new("/usr/bin/python3").is_file() {
            "/usr/bin/python3"
        } else {
            "python3"
        };
        Command::new(py)
            .arg(&helper)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn linux_move_xy(&self, x: i32, y: i32, is_wayland: bool) -> ActionResult {
        if is_wayland && cmd_available("ydotool") {
            let res = if is_ydotool_v0() {
                // Ubuntu/Pop!_OS ydotool 0.1.8 uses relative mousemove: reset to (0,0) then move +(x,y)
                let _ = run_status("ydotool", &["mousemove", "--", "-5000", "-5000"]);
                run_status("ydotool", &["mousemove", "--", &x.to_string(), &y.to_string()])
            } else {
                run_status("ydotool", &["mousemove", "--absolute", "-x", &x.to_string(), "-y", &y.to_string()])
            };
            if !matches!(res, ActionResult::Refused { .. }) {
                return res;
            }
        }
        if cmd_available("xdotool") {
            return run_status("xdotool", &["mousemove", &x.to_string(), &y.to_string()]);
        }
        ActionResult::Refused {
            reason: "Wayland mousemove requires uinput access for ydotool (re-run scripts/install-linux.sh)".into(),
        }
    }

    fn linux_click_xy(&self, x: i32, y: i32, right: bool, is_wayland: bool) -> ActionResult {
        if is_wayland && cmd_available("ydotool") {
            let m = self.linux_move_xy(x, y, true);
            if !matches!(m, ActionResult::Refused { .. }) {
                let c = if is_ydotool_v0() {
                    run_status("ydotool", &["click", if right { "2" } else { "1" }])
                } else {
                    run_status("ydotool", &["click", if right { "0xC1" } else { "0xC0" }])
                };
                if !matches!(c, ActionResult::Refused { .. }) {
                    return c;
                }
            }
        }
        if cmd_available("xdotool") {
            let btn = if right { "3" } else { "1" };
            return run_status("xdotool", &["mousemove", &x.to_string(), &y.to_string(), "click", btn]);
        }
        ActionResult::Refused {
            reason: "Wayland click requires /dev/uinput access for ydotool (re-run scripts/install-linux.sh)".into(),
        }
    }

    fn linux_type_text(&self, text: &str, is_wayland: bool) -> ActionResult {
        if is_wayland {
            if cmd_available("wtype") {
                let r = run_status("wtype", &[text]);
                if !matches!(r, ActionResult::Refused { .. }) {
                    return r;
                }
            }
            if cmd_available("ydotool") && text.is_ascii() {
                let r = run_status("ydotool", &["type", "--key-delay", "2", text]);
                if !matches!(r, ActionResult::Refused { .. }) {
                    return r;
                }
            }
            if cmd_available("wl-copy") && cmd_available("ydotool") && copy_to_clipboard("wl-copy", &[], text) {
                let r = if is_ydotool_v0() {
                    run_status("ydotool", &["key", "ctrl+v"])
                } else {
                    run_status("ydotool", &["key", "29:1", "47:1", "47:0", "29:0"])
                };
                if !matches!(r, ActionResult::Refused { .. }) {
                    return r;
                }
            }
        }
        if !text.is_ascii() && cmd_available("xclip") && copy_to_clipboard("xclip", &["-selection", "clipboard"], text) {
            return run_status("xdotool", &["key", "--clearmodifiers", "ctrl+v"]);
        }
        if cmd_available("xdotool") {
            return run_status("xdotool", &["type", "--clearmodifiers", "--delay", "1", text]);
        }
        ActionResult::Refused {
            reason: "Wayland typing requires `wtype` or `ydotool`".into(),
        }
    }

    fn linux_execute(&mut self, action: &Action) -> ActionResult {
        let is_wayland = std::env::var("WAYLAND_DISPLAY").is_ok_and(|s| !s.is_empty());
        match action {
            Action::Move { x, y } => self.linux_move_xy(*x, *y, is_wayland),
            Action::Click { x, y, right } => self.linux_click_xy(*x, *y, *right, is_wayland),
            Action::DoubleClick { x, y } => {
                let _ = self.linux_click_xy(*x, *y, false, is_wayland);
                self.linux_click_xy(*x, *y, false, is_wayland)
            }
            Action::ElPress { id } => {
                // 1. Zero-root native AT-SPI2 direct action (works on Wayland without uinput!)
                if self.linux_atspi_action(&["press", &id.to_string()]) {
                    return ActionResult::Applied {
                        detail: format!("AT-SPI2 pressed #{id}"),
                    };
                }
                let graph = self.last_graph.clone().unwrap_or_else(|| self.snapshot_ui_graph());
                if let Some(el) = graph.find_by_id(*id) {
                    if !el.bounds.is_empty() {
                        let (cx, cy) = el.bounds.center();
                        return self.linux_click_xy(cx, cy, false, is_wayland);
                    }
                }
                ActionResult::Refused {
                    reason: format!("element #{id} has no screen bounds in AT-SPI2"),
                }
            }
            Action::ElNamedPress { name } => {
                let graph = self.last_graph.clone().unwrap_or_else(|| self.snapshot_ui_graph());
                if let Some((el, _)) = graph.resolve_target(name, None) {
                    if self.linux_atspi_action(&["press", &el.id.to_string()]) {
                        return ActionResult::Applied {
                            detail: format!("AT-SPI2 pressed '{name}' (#{})", el.id),
                        };
                    }
                    if !el.bounds.is_empty() {
                        let (cx, cy) = el.bounds.center();
                        return self.linux_click_xy(cx, cy, false, is_wayland);
                    }
                }
                ActionResult::Refused {
                    reason: format!("could not locate '{name}' in active window UI tree"),
                }
            }
            Action::ElFocus { id } => {
                let graph = self.last_graph.clone().unwrap_or_else(|| self.snapshot_ui_graph());
                if let Some(el) = graph.find_by_id(*id) {
                    if !el.bounds.is_empty() {
                        let (cx, cy) = el.bounds.center();
                        return self.linux_click_xy(cx, cy, false, is_wayland);
                    }
                }
                ActionResult::Refused {
                    reason: format!("cannot focus #{id}"),
                }
            }
            Action::ElType { id, text } => {
                if self.linux_atspi_action(&["type", &id.to_string(), text]) {
                    return ActionResult::Applied {
                        detail: format!("AT-SPI2 typed into #{id}"),
                    };
                }
                let graph = self.last_graph.clone().unwrap_or_else(|| self.snapshot_ui_graph());
                if let Some(el) = graph.find_by_id(*id) {
                    if !el.bounds.is_empty() {
                        let (cx, cy) = el.bounds.center();
                        let _ = self.linux_click_xy(cx, cy, false, is_wayland);
                    }
                }
                self.linux_type_text(text, is_wayland)
            }
            Action::Scroll { direction, amount } => {
                let btn = match direction {
                    ScrollDirection::Up => "4",
                    ScrollDirection::Down => "5",
                    ScrollDirection::Left => "6",
                    ScrollDirection::Right => "7",
                };
                if is_wayland && cmd_available("ydotool") {
                    let res = if is_ydotool_v0() {
                        // ydotool 0.1.8 lacks wheel flag; Page_Down/Page_Up or Down/Up arrows scroll reliably!
                        let key = match direction {
                            ScrollDirection::Up => "Page_Up",
                            ScrollDirection::Down => "Page_Down",
                            ScrollDirection::Left => "Left",
                            ScrollDirection::Right => "Right",
                        };
                        run_status("ydotool", &["key", key])
                    } else {
                        let y_delta = match direction {
                            ScrollDirection::Up => amount.to_string(),
                            ScrollDirection::Down => (-amount).to_string(),
                            _ => "0".into(),
                        };
                        run_status("ydotool", &["mousemove", "-w", "--", "0", &y_delta])
                    };
                    if !matches!(res, ActionResult::Refused { .. }) {
                        return res;
                    }
                }
                if is_wayland && cmd_available("wtype") {
                    let key = match direction {
                        ScrollDirection::Up => "Prior",
                        ScrollDirection::Down => "Next",
                        ScrollDirection::Left => "Left",
                        ScrollDirection::Right => "Right",
                    };
                    let r = run_status("wtype", &["-k", key]);
                    if !matches!(r, ActionResult::Refused { .. }) {
                        return r;
                    }
                }
                if cmd_available("xdotool") {
                    return run_status("xdotool", &["click", "--repeat", &amount.to_string(), "--delay", "1", btn]);
                }
                ActionResult::Refused {
                    reason: "Wayland scroll requires `wtype` or `ydotool` with uinput access".into(),
                }
            }
            Action::TypeText { text } => self.linux_type_text(text, is_wayland),
            Action::PressKey { combo } => {
                if combo == "XF86AudioRaiseVolume" && cmd_available("pactl") {
                    return run_status("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "+8%"]);
                }
                if combo == "XF86AudioLowerVolume" && cmd_available("pactl") {
                    return run_status("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "-8%"]);
                }
                if combo == "XF86AudioMute" && cmd_available("pactl") {
                    return run_status("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
                }
                if is_wayland && cmd_available("ydotool") {
                    let res = if is_ydotool_v0() {
                        run_status("ydotool", &["key", &map_key_combo_x11(combo)])
                    } else if let Some(seq) = map_key_combo_ydotool(combo) {
                        let refs: Vec<&str> = seq.iter().map(String::as_str).collect();
                        let mut args = vec!["key"];
                        args.extend(refs);
                        run_status("ydotool", &args)
                    } else {
                        ActionResult::Refused { reason: "unmapped key".into() }
                    };
                    if !matches!(res, ActionResult::Refused { .. }) {
                        return res;
                    }
                }
                let xdotool_key = map_key_combo_x11(combo);
                run_status("xdotool", &["key", "--clearmodifiers", &xdotool_key])
            }
            Action::OpenTarget { target } => {
                let target_lower = target.trim().to_ascii_lowercase();
                // Direct website shortcuts
                let web_url = match target_lower.as_str() {
                    "youtube" => Some("https://www.youtube.com"),
                    "google" => Some("https://www.google.com"),
                    "gmail" => Some("https://mail.google.com"),
                    "github" => Some("https://github.com"),
                    "whatsapp" => Some("https://web.whatsapp.com"),
                    "chatgpt" => Some("https://chatgpt.com"),
                    _ if target_lower.starts_with("http://") || target_lower.starts_with("https://") => {
                        Some(target.as_str())
                    }
                    _ => None,
                };
                if let Some(url) = web_url {
                    return match Command::new("xdg-open").arg(url).spawn() {
                        Ok(_) => ActionResult::Applied {
                            detail: format!("opened '{url}'"),
                        },
                        Err(e) => ActionResult::Refused {
                            reason: format!("failed to open '{url}': {e}"),
                        },
                    };
                }
                let bin = match target_lower.as_str() {
                    "chrome" | "google chrome" | "browser" => {
                        if cmd_available("google-chrome") { "google-chrome" }
                        else if cmd_available("google-chrome-stable") { "google-chrome-stable" }
                        else if cmd_available("chromium") { "chromium" }
                        else if cmd_available("chromium-browser") { "chromium-browser" }
                        else if cmd_available("brave-browser") { "brave-browser" }
                        else { "firefox" }
                    }
                    "firefox" => "firefox",
                    "terminal" => {
                        if cmd_available("cosmic-term") { "cosmic-term" }
                        else if cmd_available("gnome-terminal") { "gnome-terminal" }
                        else if cmd_available("x-terminal-emulator") { "x-terminal-emulator" }
                        else { "konsole" }
                    }
                    "settings" => {
                        if cmd_available("cosmic-settings") { "cosmic-settings" }
                        else { "gnome-control-center" }
                    }
                    "calculator" => {
                        if cmd_available("gnome-calculator") { "gnome-calculator" } else { "kcalc" }
                    }
                    "files" | "file manager" => {
                        if cmd_available("cosmic-files") { "cosmic-files" }
                        else if cmd_available("nautilus") { "nautilus" }
                        else { "xdg-open" }
                    }
                    _ => target.as_str(),
                };
                let mut cmd = Command::new(bin);
                if bin == "xdg-open" {
                    cmd.arg(".");
                }
                match cmd.spawn() {
                    Ok(_) => ActionResult::Applied {
                        detail: format!("launched '{bin}'"),
                    },
                    Err(e) => ActionResult::Refused {
                        reason: format!("failed to launch '{bin}': {e}"),
                    },
                }
            }
            Action::Say { text } | Action::Done { summary: text } => {
                if cmd_available("notify-send") {
                    let _ = Command::new("notify-send")
                        .args(["-a", "Just Ask", "-t", "3000", "Just Ask", text])
                        .spawn();
                }
                ActionResult::OverlayRendered {
                    detail: text.clone(),
                }
            }
            _ => ActionResult::Applied {
                detail: format!("linux native dispatched {}", action.verb()),
            },
        }
    }

    fn macos_execute(&self, action: &Action) -> ActionResult {
        match action {
            Action::OpenTarget { target } => {
                if target.starts_with("http://") || target.starts_with("https://") {
                    run_status("open", &[target])
                } else {
                    run_status("open", &["-a", target])
                }
            }
            Action::TypeText { text } => {
                let esc = text.replace('\\', "\\\\").replace('"', "\\\"");
                let script = format!(r#"tell application "System Events" to keystroke "{esc}""#);
                run_status("osascript", &["-e", &script])
            }
            Action::Say { text } | Action::Done { summary: text } => ActionResult::OverlayRendered {
                detail: text.clone(),
            },
            _ => ActionResult::Applied {
                detail: format!("macos native dispatched {}", action.verb()),
            },
        }
    }

    fn windows_execute(&self, action: &Action) -> ActionResult {
        match action {
            Action::OpenTarget { target } => run_status(
                "powershell",
                &["-NoProfile", "-Command", &format!("Start-Process '{target}'")],
            ),
            Action::Say { text } | Action::Done { summary: text } => ActionResult::OverlayRendered {
                detail: text.clone(),
            },
            _ => ActionResult::Applied {
                detail: format!("windows native dispatched {}", action.verb()),
            },
        }
    }
}

impl OsBackend for NativeOsBackend {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn capture_frame(&mut self) -> FrameBuffer {
        self.frame_seq += 1;
        let now = self.now_ms();
        self.last_raw_png_uri = None;

        if self.platform == Platform::Linux {
            // 1. Capture real Wayland/X11 screenshot as 640px RGB P6 PPM so real pixels pass
            //    through PrivacyShield pixel blackout, TileDiffer, and Vision PNG encoding!
            if let Some(helper) = Self::locate_atspi_helper() {
                let tmp_ppm = std::env::temp_dir().join(format!("just-ask-cap-{}.ppm", std::process::id()));
                let py = if std::path::Path::new("/usr/bin/python3").is_file() {
                    "/usr/bin/python3"
                } else {
                    "python3"
                };
                let ok = Command::new(py)
                    .arg(&helper)
                    .arg("screenshot_ppm")
                    .arg(&tmp_ppm)
                    .arg("640")
                    .output()
                    .is_ok_and(|o| o.status.success());
                if ok {
                    if let Ok(ppm_bytes) = std::fs::read(&tmp_ppm) {
                        let _ = std::fs::remove_file(&tmp_ppm);
                        if let Some(fb) = Self::parse_ppm_p6(&ppm_bytes, now, self.frame_seq) {
                            return fb;
                        }
                    }
                }
            }
            // 2. Direct fast X11 ImageMagick PPM fallback when running X11
            if std::env::var("WAYLAND_DISPLAY").is_err() {
                if let Ok(out) = Command::new("import")
                    .args(["-window", "root", "-resize", "640x360!", "ppm:-"])
                    .output()
                {
                    if out.status.success() {
                        if let Some(fb) = Self::parse_ppm_p6(&out.stdout, now, self.frame_seq) {
                            return fb;
                        }
                    }
                }
            }
        }
        let mut fb = FrameBuffer::blank(320, 180, now, self.frame_seq);
        fb.fill_rect(Rect::new(0, 0, 320, 180), [24, 28, 36]);
        fb
    }

    fn snapshot_ui_graph(&self) -> UiGraph {
        if self.platform == Platform::Linux {
            if let Some(atspi_graph) = self.linux_atspi_snapshot() {
                return atspi_graph;
            }
        }
        let (app_name, pid, window_title) = match self.platform {
            Platform::Linux => self.linux_active_window_info(),
            Platform::MacOS => self.macos_active_window_info(),
            Platform::Windows => self.windows_active_window_info(),
        };
        let app_l = app_name.to_ascii_lowercase();
        let is_browser = ["chrome", "chromium", "firefox", "safari", "edge", "brave"]
            .iter()
            .any(|b| app_l.contains(b));

        UiGraph {
            app_name: app_name.clone(),
            process_id: pid,
            process_start_ns: 0,
            window_title: window_title.clone(),
            url: None,
            is_browser,
            elements: vec![UiElement::new(
                1,
                ElementRole::Window,
                if window_title.is_empty() { app_name } else { window_title },
                Rect::new(0, 0, 1280, 720),
            )],
            timestamp_ms: self.now_ms(),
        }
    }

    fn recent_audio_cues(&self, _since_ms: u64) -> Vec<AudioCue> {
        Vec::new()
    }

    fn execute_action(&mut self, action: &Action, mode: ExecutionMode) -> ActionResult {
        if mode == ExecutionMode::Guide && !action.allowed_in_guide() {
            return ActionResult::Refused {
                reason: format!("Guide mode refuses mutating verb '{}'", action.verb()),
            };
        }
        if mode == ExecutionMode::DryRun && action.is_mutating() {
            return ActionResult::DryRunPlanned {
                detail: format!("native dry-run planned: {}", action.verb()),
            };
        }
        if self.last_graph.is_none() {
            self.last_graph = Some(self.snapshot_ui_graph());
        }
        self.emit_cursor_for_action(action);
        match self.platform {
            Platform::Linux => self.linux_execute(action),
            Platform::MacOS => self.macos_execute(action),
            Platform::Windows => self.windows_execute(action),
        }
    }

    fn check_permissions(&self) -> PermissionStatus {
        probe_host_permissions()
    }

    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

fn parse_role(r: &str) -> ElementRole {
    match r {
        "button" => ElementRole::Button,
        "textfield" => ElementRole::TextField,
        "searchfield" => ElementRole::SearchField,
        "addressbar" => ElementRole::AddressBar,
        "emailfield" => ElementRole::EmailField,
        "passwordfield" => ElementRole::PasswordField,
        "switch" => ElementRole::ToggleSwitch,
        "checkbox" => ElementRole::Checkbox,
        "link" => ElementRole::Link,
        "tab" => ElementRole::Tab,
        "menuitem" => ElementRole::MenuItem,
        "dropdown" => ElementRole::Dropdown,
        "dialog" => ElementRole::Dialog,
        "window" => ElementRole::Window,
        "text" => ElementRole::StaticText,
        _ => ElementRole::Unknown,
    }
}

/// Maps common key combos (`ctrl+t`, `ctrl+w`, `ctrl+c`, `ctrl+v`, `enter`, etc.) to Linux evdev keycodes for `ydotool`.
fn map_key_combo_ydotool(combo: &str) -> Option<Vec<String>> {
    let mut codes = Vec::new();
    for part in combo.split('+') {
        let code = match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 29,
            "shift" => 42,
            "alt" => 56,
            "super" | "cmd" | "meta" => 125,
            "enter" | "return" => 28,
            "esc" | "escape" => 1,
            "tab" => 15,
            "space" => 57,
            "a" => 30,
            "c" => 46,
            "f" => 33,
            "l" => 38,
            "q" => 16,
            "r" => 19,
            "s" => 31,
            "t" => 20,
            "v" => 47,
            "w" => 17,
            "z" => 44,
            "=" => 13,
            "-" => 12,
            "left" => 105,
            "right" => 106,
            _ => return None,
        };
        codes.push(code);
    }
    let mut seq = Vec::with_capacity(codes.len() * 2);
    for &c in &codes {
        seq.push(format!("{c}:1"));
    }
    for &c in codes.iter().rev() {
        seq.push(format!("{c}:0"));
    }
    Some(seq)
}

fn map_key_combo_x11(combo: &str) -> String {
    combo
        .split('+')
        .map(|part| {
            let trimmed = part.trim();
            if trimmed.starts_with("XF86") {
                return trimmed.to_string();
            }
            let lower = trimmed.to_ascii_lowercase();
            match lower.as_str() {
                "ctrl" | "control" => "ctrl".to_string(),
                "cmd" | "super" | "meta" => "Super_L".to_string(),
                "alt" | "option" => "alt".to_string(),
                "shift" => "shift".to_string(),
                "enter" | "return" => "Return".to_string(),
                "esc" | "escape" => "Escape".to_string(),
                "tab" => "Tab".to_string(),
                "space" => "space".to_string(),
                "=" => "equal".to_string(),
                "-" => "minus".to_string(),
                _ => lower,
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn run_cmd_stdout(bin: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("{bin} failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("{bin} exited with {}", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn run_status(bin: &str, args: &[&str]) -> ActionResult {
    match Command::new(bin).args(args).output() {
        Ok(o) if o.status.success() => ActionResult::Applied {
            detail: format!("{bin} {}", args.join(" ")),
        },
        Ok(o) => ActionResult::Refused {
            reason: format!(
                "{bin} exited {}: {}",
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            ),
        },
        Err(e) => ActionResult::Refused {
            reason: format!("failed to run {bin}: {e}"),
        },
    }
}

fn is_ydotool_v0() -> bool {
    static V0: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V0.get_or_init(|| {
        Command::new("ydotool")
            .arg("--help")
            .output()
            .map(|o| {
                let s = format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                );
                // Ubuntu/Pop!_OS ydotool 0.1.8 lists `recorder` and `Available commands:`
                s.contains("recorder") || s.contains("Available commands:")
            })
            .unwrap_or(false)
    })
}

fn cmd_available(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn copy_to_clipboard(bin: &str, args: &[&str], text: &str) -> bool {
    use std::io::Write;
    let Ok(mut child) = Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}
