//! Canonical Action AST, Execution Modes, Platform abstraction, and resilient
//! line-stream / tool-call parser (fixes Freefall #3721 raw XML tool-call bugs).

use std::fmt;

pub const MAX_TYPE_CHARS: usize = 2_000;
pub const MAX_ACT_LINES: usize = 12;
pub const MAX_WAIT_MS: u64 = 10_000;
pub const MAX_SEMANTIC_WAIT_MS: u64 = 5_000;
pub const MAX_STROKES_PER_TURN: usize = 6;
pub const MAX_ELEMENT_ID: u32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOS,
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOS
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Linux
        }
    }

    pub fn primary_modifier(self) -> &'static str {
        match self {
            Self::MacOS => "cmd",
            Self::Windows | Self::Linux => "ctrl",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MacOS => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// Plans and animates targets; never posts OS input.
    DryRun,
    /// Operates via OS Accessibility without moving the physical cursor.
    Background,
    /// Uses real mouse/keyboard; yields immediately on physical user input.
    Drive,
    /// Points, draws, and explains only; mutating verbs are hardcoded refused.
    Guide,
}

impl ExecutionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DryRun => "dry-run",
            Self::Background => "background",
            Self::Drive => "drive",
            Self::Guide => "guide",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseSpeed {
    Deliberate,
    Balanced,
    Fast,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    // Pointer actions
    Move { x: i32, y: i32 },
    Click { x: i32, y: i32, right: bool },
    DoubleClick { x: i32, y: i32 },
    Drag { from_x: i32, from_y: i32, to_x: i32, to_y: i32 },
    Scroll { direction: ScrollDirection, amount: i32 },

    // Keyboard & system actions
    TypeText { text: String },
    PressKey { combo: String },
    OpenTarget { target: String },
    QuitApp { app: String },
    MenuPath { path: Vec<String> },

    // Accessibility element verbs (cursor-free Background & accurate Drive)
    ElPress { id: u32 },
    ElType { id: u32, text: String },
    ElFocus { id: u32 },
    ElToggle { id: u32, desired: bool },
    ElNamedPress { name: String },

    // Event-driven synchronization (eliminates fixed sleeps)
    WaitMs { ms: u64 },
    WaitFor { text: String, timeout_ms: u64 },
    WaitGone { text: String, timeout_ms: u64 },

    // Overlay / Guide verbs (never mutate external apps)
    PointAt { x: i32, y: i32, label: String },
    PointEl { id: u32, label: String },
    Circle { x: i32, y: i32, radius: i32, label: String },
    Arrow { from_x: i32, from_y: i32, to_x: i32, to_y: i32, label: String },
    Highlight { x: i32, y: i32, w: i32, h: i32, label: String },
    ClearOverlay,

    // Conversational / Control
    Say { text: String },
    Done { summary: String },
    StopAll,
}

impl Action {
    /// True if this action mutates application or OS state outside Just Ask's overlay.
    pub fn is_mutating(&self) -> bool {
        matches!(
            self,
            Self::Click { .. }
                | Self::DoubleClick { .. }
                | Self::Drag { .. }
                | Self::Scroll { .. }
                | Self::TypeText { .. }
                | Self::PressKey { .. }
                | Self::OpenTarget { .. }
                | Self::QuitApp { .. }
                | Self::MenuPath { .. }
                | Self::ElPress { .. }
                | Self::ElType { .. }
                | Self::ElFocus { .. }
                | Self::ElToggle { .. }
                | Self::ElNamedPress { .. }
        )
    }

    /// True if this action is permitted in Guide mode (hardcoded allowlist).
    pub fn allowed_in_guide(&self) -> bool {
        matches!(
            self,
            Self::Say { .. }
                | Self::Done { .. }
                | Self::StopAll
                | Self::WaitMs { .. }
                | Self::WaitFor { .. }
                | Self::WaitGone { .. }
                | Self::PointAt { .. }
                | Self::PointEl { .. }
                | Self::Circle { .. }
                | Self::Arrow { .. }
                | Self::Highlight { .. }
                | Self::ClearOverlay
        )
    }

    pub fn verb(&self) -> &'static str {
        match self {
            Self::Move { .. } => "move",
            Self::Click { right: true, .. } => "right_click",
            Self::Click { right: false, .. } => "click",
            Self::DoubleClick { .. } => "double_click",
            Self::Drag { .. } => "drag",
            Self::Scroll { .. } => "scroll",
            Self::TypeText { .. } => "type",
            Self::PressKey { .. } => "press",
            Self::OpenTarget { .. } => "open",
            Self::QuitApp { .. } => "quit",
            Self::MenuPath { .. } => "menu",
            Self::ElPress { .. } => "el_press",
            Self::ElType { .. } => "el_type",
            Self::ElFocus { .. } => "el_focus",
            Self::ElToggle { .. } => "el_toggle",
            Self::ElNamedPress { .. } => "el_named_press",
            Self::WaitMs { .. } => "wait",
            Self::WaitFor { .. } => "wait_for",
            Self::WaitGone { .. } => "wait_gone",
            Self::PointAt { .. } => "point",
            Self::PointEl { .. } => "el_point",
            Self::Circle { .. } => "circle",
            Self::Arrow { .. } => "arrow",
            Self::Highlight { .. } => "highlight",
            Self::ClearOverlay => "clear_overlay",
            Self::Say { .. } => "say",
            Self::Done { .. } => "done",
            Self::StopAll => "stop",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: String,
    pub reason: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "action parse error ({}): '{}'", self.reason, self.line)
    }
}

impl std::error::Error for ParseError {}

/// Parses a single canonical action line (e.g., `press #2`, `type #1 "Jev"`, `click 420 180`).
/// Also strips accidental `<tool_call>` / markdown backtick wrappers emitted by local LLMs.
pub fn parse_action_line(raw: &str) -> Result<Option<Action>, ParseError> {
    let cleaned = strip_llm_wrappers(raw);
    if cleaned.is_empty() || cleaned.starts_with('#') || cleaned.starts_with("//") {
        return Ok(None);
    }

    let (verb_raw, rest) = split_first_token(cleaned);
    let verb = verb_raw.to_ascii_lowercase();

    match verb.as_str() {
        "stop" | "abort" | "halt" => Ok(Some(Action::StopAll)),
        "clear" | "clear_overlay" => Ok(Some(Action::ClearOverlay)),
        "say" => Ok(Some(Action::Say {
            text: unquote_or_trim(rest),
        })),
        "done" => Ok(Some(Action::Done {
            summary: unquote_or_trim(rest),
        })),
        "open" => {
            let target = unquote_or_trim(rest);
            if target.is_empty() {
                return Err(err(raw, "missing target for open"));
            }
            Ok(Some(Action::OpenTarget { target }))
        }
        "quit" | "close_app" => {
            let app = unquote_or_trim(rest);
            if app.is_empty() {
                return Err(err(raw, "missing app for quit"));
            }
            Ok(Some(Action::QuitApp { app }))
        }
        "move" => {
            let nums = parse_ints(rest, 2, raw)?;
            Ok(Some(Action::Move {
                x: nums[0],
                y: nums[1],
            }))
        }
        "click" => {
            let nums = parse_ints(rest, 2, raw)?;
            Ok(Some(Action::Click {
                x: nums[0],
                y: nums[1],
                right: false,
            }))
        }
        "right" | "right_click" | "right-click" => {
            let r = rest.trim_start();
            let r = r.strip_prefix("click").unwrap_or(r).trim_start();
            let nums = parse_ints(r, 2, raw)?;
            Ok(Some(Action::Click {
                x: nums[0],
                y: nums[1],
                right: true,
            }))
        }
        "double" | "double_click" | "double-click" => {
            let r = rest.trim_start();
            let r = r.strip_prefix("click").unwrap_or(r).trim_start();
            let nums = parse_ints(r, 2, raw)?;
            Ok(Some(Action::DoubleClick {
                x: nums[0],
                y: nums[1],
            }))
        }
        "drag" => {
            let nums = parse_ints(rest, 4, raw)?;
            Ok(Some(Action::Drag {
                from_x: nums[0],
                from_y: nums[1],
                to_x: nums[2],
                to_y: nums[3],
            }))
        }
        "scroll" => {
            let (dir_tok, rem) = split_first_token(rest);
            let direction = match dir_tok.to_ascii_lowercase().as_str() {
                "up" => ScrollDirection::Up,
                "down" => ScrollDirection::Down,
                "left" => ScrollDirection::Left,
                "right" => ScrollDirection::Right,
                _ => return Err(err(raw, "invalid scroll direction")),
            };
            let amount = rem
                .trim()
                .parse::<i32>()
                .unwrap_or(3)
                .clamp(1, 50);
            Ok(Some(Action::Scroll { direction, amount }))
        }
        "type" => {
            let r = rest.trim_start();
            if let Some(after_hash) = r.strip_prefix('#') {
                let (id_str, text_part) = split_first_token(after_hash);
                let id = parse_el_id(id_str, raw)?;
                let text = unquote_or_trim(text_part);
                if text.chars().count() > MAX_TYPE_CHARS {
                    return Err(err(raw, "type exceeds MAX_TYPE_CHARS"));
                }
                Ok(Some(Action::ElType { id, text }))
            } else {
                let text = unquote_or_trim(r);
                if text.chars().count() > MAX_TYPE_CHARS {
                    return Err(err(raw, "type exceeds MAX_TYPE_CHARS"));
                }
                Ok(Some(Action::TypeText { text }))
            }
        }
        "press" => {
            let r = rest.trim();
            if let Some(after_hash) = r.strip_prefix('#') {
                let id = parse_el_id(after_hash.trim(), raw)?;
                Ok(Some(Action::ElPress { id }))
            } else if r.starts_with('"') && r.ends_with('"') && r.len() >= 2 {
                Ok(Some(Action::ElNamedPress {
                    name: unquote_or_trim(r),
                }))
            } else if !r.is_empty() {
                Ok(Some(Action::PressKey {
                    combo: r.to_ascii_lowercase(),
                }))
            } else {
                Err(err(raw, "missing target for press"))
            }
        }
        "focus" => {
            let r = rest.trim();
            let after_hash = r
                .strip_prefix('#')
                .ok_or_else(|| err(raw, "focus requires #ID"))?;
            let id = parse_el_id(after_hash.trim(), raw)?;
            Ok(Some(Action::ElFocus { id }))
        }
        "toggle" => {
            let r = rest.trim();
            let after_hash = r
                .strip_prefix('#')
                .ok_or_else(|| err(raw, "toggle requires #ID on|off"))?;
            let (id_str, state_str) = split_first_token(after_hash);
            let id = parse_el_id(id_str, raw)?;
            let desired = match state_str.trim().to_ascii_lowercase().as_str() {
                "on" | "true" | "1" | "enable" => true,
                "off" | "false" | "0" | "disable" => false,
                _ => return Err(err(raw, "toggle requires on/off")),
            };
            Ok(Some(Action::ElToggle { id, desired }))
        }
        "menu" => {
            let parts: Vec<String> = unquote_or_trim(rest)
                .split('>')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if parts.is_empty() {
                return Err(err(raw, "empty menu path"));
            }
            Ok(Some(Action::MenuPath { path: parts }))
        }
        "wait" => {
            let ms = rest.trim().parse::<u64>().unwrap_or(250).min(MAX_WAIT_MS);
            Ok(Some(Action::WaitMs { ms }))
        }
        "wait_for" => Ok(Some(Action::WaitFor {
            text: unquote_or_trim(rest),
            timeout_ms: MAX_SEMANTIC_WAIT_MS,
        })),
        "wait_gone" => Ok(Some(Action::WaitGone {
            text: unquote_or_trim(rest),
            timeout_ms: MAX_SEMANTIC_WAIT_MS,
        })),
        "point" => {
            let r = rest.trim();
            if let Some(after_hash) = r.strip_prefix('#') {
                let (id_str, label_part) = split_first_token(after_hash);
                let id = parse_el_id(id_str, raw)?;
                Ok(Some(Action::PointEl {
                    id,
                    label: unquote_or_trim(label_part),
                }))
            } else {
                let toks: Vec<&str> = r.splitn(3, char::is_whitespace).collect();
                if toks.len() < 2 {
                    return Err(err(raw, "point requires X Y [label]"));
                }
                let x = toks[0].parse::<i32>().map_err(|_| err(raw, "bad x"))?;
                let y = toks[1].parse::<i32>().map_err(|_| err(raw, "bad y"))?;
                let label = toks.get(2).map(|s| unquote_or_trim(s)).unwrap_or_default();
                Ok(Some(Action::PointAt { x, y, label }))
            }
        }
        "circle" => {
            let toks: Vec<&str> = rest.trim().splitn(4, char::is_whitespace).collect();
            if toks.len() < 3 {
                return Err(err(raw, "circle requires X Y R [label]"));
            }
            Ok(Some(Action::Circle {
                x: toks[0].parse::<i32>().map_err(|_| err(raw, "bad x"))?,
                y: toks[1].parse::<i32>().map_err(|_| err(raw, "bad y"))?,
                radius: toks[2].parse::<i32>().map_err(|_| err(raw, "bad r"))?,
                label: toks.get(3).map(|s| unquote_or_trim(s)).unwrap_or_default(),
            }))
        }
        _ => Err(err(raw, &format!("unknown verb '{verb}'"))),
    }
}

/// Parses a multi-line LLM stream response into bounded Action steps.
/// Transparently recovers from `<tool_call>` XML wrappers and fenced code blocks.
pub fn parse_action_block(block: &str) -> Vec<Action> {
    let mut actions = Vec::new();
    let mut strokes = 0usize;

    for raw_line in block.lines() {
        if actions.len() >= MAX_ACT_LINES {
            break;
        }
        if let Ok(Some(act)) = parse_action_line(raw_line) {
            if matches!(act, Action::Drag { .. }) {
                strokes += 1;
                if strokes > MAX_STROKES_PER_TURN {
                    continue;
                }
            }
            actions.push(act);
        }
    }
    actions
}

fn strip_llm_wrappers(raw: &str) -> &str {
    let mut s = raw.trim();
    if s.starts_with("```") {
        return "";
    }
    for prefix in ["<tool_call>", "</tool_call>", "<action>", "</action>", "- ", "* "] {
        if let Some(stripped) = s.strip_prefix(prefix) {
            s = stripped.trim();
        }
    }
    for suffix in ["</tool_call>", "</action>"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim();
        }
    }
    s
}

fn split_first_token(s: &str) -> (&str, &str) {
    let s = s.trim();
    match s.find(char::is_whitespace) {
        Some(idx) => (&s[..idx], s[idx..].trim_start()),
        None => (s, ""),
    }
}

fn parse_el_id(s: &str, raw: &str) -> Result<u32, ParseError> {
    let id = s
        .trim_end_matches(|c: char| !c.is_ascii_digit())
        .parse::<u32>()
        .map_err(|_| err(raw, "invalid element id"))?;
    if id == 0 || id > MAX_ELEMENT_ID {
        return Err(err(raw, "element id out of bounds"));
    }
    Ok(id)
}

fn parse_ints(s: &str, count: usize, raw: &str) -> Result<Vec<i32>, ParseError> {
    let vals: Result<Vec<i32>, _> = s
        .split_whitespace()
        .take(count)
        .map(|t| t.trim_matches(',').parse::<i32>())
        .collect();
    let vals = vals.map_err(|_| err(raw, "expected integer coordinates"))?;
    if vals.len() < count {
        return Err(err(raw, "insufficient coordinate arguments"));
    }
    Ok(vals)
}

fn unquote_or_trim(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        s.to_string()
    }
}

fn err(raw: &str, reason: &str) -> ParseError {
    ParseError {
        line: raw.to_string(),
        reason: reason.to_string(),
    }
}
