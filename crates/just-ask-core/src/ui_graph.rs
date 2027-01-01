//! Semantic OS Accessibility & UI Graph (Subsystem A4 + Tier-1 Grounding).
//! Explicitly models toggle states, enabled/disabled states, secure/password fields,
//! and semantic roles (address bar vs email input) to eliminate Freefall issues
//! #3712, #3728, and #3730 across macOS, Windows, and Linux.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub const fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementRole {
    Button,
    TextField,
    SearchField,
    AddressBar,
    EmailField,
    PasswordField,
    ToggleSwitch,
    Checkbox,
    Link,
    Tab,
    MenuItem,
    Dropdown,
    Dialog,
    Window,
    StaticText,
    Unknown,
}

impl ElementRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::TextField => "textfield",
            Self::SearchField => "searchfield",
            Self::AddressBar => "addressbar",
            Self::EmailField => "emailfield",
            Self::PasswordField => "passwordfield",
            Self::ToggleSwitch => "switch",
            Self::Checkbox => "checkbox",
            Self::Link => "link",
            Self::Tab => "tab",
            Self::MenuItem => "menuitem",
            Self::Dropdown => "dropdown",
            Self::Dialog => "dialog",
            Self::Window => "window",
            Self::StaticText => "text",
            Self::Unknown => "element",
        }
    }

    pub fn is_text_input(self) -> bool {
        matches!(
            self,
            Self::TextField
                | Self::SearchField
                | Self::AddressBar
                | Self::EmailField
                | Self::PasswordField
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleState {
    Off,
    On,
    Indeterminate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiElement {
    pub id: u32,
    pub role: ElementRole,
    pub label: String,
    pub placeholder: String,
    pub value: String,
    pub parent_label: String,
    pub bounds: Rect,
    pub enabled: bool,
    pub focused: bool,
    pub visible: bool,
    pub is_secure: bool,
    pub toggle_state: Option<ToggleState>,
}

impl UiElement {
    pub fn new(id: u32, role: ElementRole, label: impl Into<String>, bounds: Rect) -> Self {
        let is_secure = matches!(role, ElementRole::PasswordField);
        Self {
            id,
            role,
            label: label.into(),
            placeholder: String::new(),
            value: String::new(),
            parent_label: String::new(),
            bounds,
            enabled: true,
            focused: false,
            visible: true,
            is_secure,
            toggle_state: matches!(role, ElementRole::ToggleSwitch | ElementRole::Checkbox)
                .then_some(ToggleState::Off),
        }
    }

    pub fn effective_name(&self) -> &str {
        if !self.label.trim().is_empty() {
            self.label.trim()
        } else if !self.placeholder.trim().is_empty() {
            self.placeholder.trim()
        } else {
            self.parent_label.trim()
        }
    }

    /// Safe description that NEVER leaks secure/password field values.
    pub fn safe_summary_line(&self) -> String {
        let state = match self.toggle_state {
            Some(ToggleState::On) => " [ON]",
            Some(ToggleState::Off) => " [OFF]",
            Some(ToggleState::Indeterminate) => " [MIXED]",
            None => "",
        };
        let dis = if !self.enabled { " [DISABLED]" } else { "" };
        let foc = if self.focused { " [FOCUSED]" } else { "" };
        let val = if self.is_secure {
            " value=[REDACTED_PASSWORD]".to_string()
        } else if !self.value.is_empty() {
            let truncated: String = self.value.chars().take(48).collect();
            format!(" val=\"{truncated}\"")
        } else {
            String::new()
        };
        format!(
            "#{} {} \"{}\"{}{}{}{}",
            self.id,
            self.role.as_str(),
            self.effective_name(),
            state,
            dis,
            foc,
            val
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiGraph {
    pub app_name: String,
    pub process_id: u32,
    pub process_start_ns: u64,
    pub window_title: String,
    pub url: Option<String>,
    pub is_browser: bool,
    pub elements: Vec<UiElement>,
    pub timestamp_ms: u64,
}

impl UiGraph {
    pub fn find_by_id(&self, id: u32) -> Option<&UiElement> {
        self.elements.iter().find(|e| e.id == id)
    }

    pub fn find_by_id_mut(&mut self, id: u32) -> Option<&mut UiElement> {
        self.elements.iter_mut().find(|e| e.id == id)
    }

    pub fn focused_element(&self) -> Option<&UiElement> {
        self.elements.iter().find(|e| e.focused)
    }

    pub fn address_bar(&self) -> Option<&UiElement> {
        // Explicit role distinction: NEVER mistakes an EmailField for a browser AddressBar (fixes #3730)
        self.elements
            .iter()
            .find(|e| e.role == ElementRole::AddressBar && e.enabled && e.visible)
    }

    pub fn search_field(&self) -> Option<&UiElement> {
        self.elements
            .iter()
            .find(|e| e.role == ElementRole::SearchField && e.enabled && e.visible)
            .or_else(|| {
                self.elements.iter().find(|e| {
                    e.role == ElementRole::TextField
                        && e.enabled
                        && e.visible
                        && (e.label.to_ascii_lowercase().contains("search")
                            || e.placeholder.to_ascii_lowercase().contains("search"))
                })
            })
    }

    /// Tier-1 Semantic UI Graph Grounding: resolves a target name + optional role hint
    /// directly in < 1 ms without invoking a Vision LLM.
    pub fn resolve_target(&self, query: &str, role_hint: Option<ElementRole>) -> Option<(&UiElement, f32)> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        let q_tokens: Vec<&str> = q.split_whitespace().collect();

        let mut best: Option<(&UiElement, f32)> = None;
        for el in &self.elements {
            if !el.visible || !el.enabled || el.is_secure {
                continue;
            }
            if let Some(hint) = role_hint
                && el.role != hint
            {
                continue;
            }
            let name = el.effective_name().to_ascii_lowercase();
            let placeholder = el.placeholder.to_ascii_lowercase();

            let mut score = 0.0f32;
            if name == q || placeholder == q {
                score = 1.0;
            } else if name.contains(&q) || placeholder.contains(&q) {
                score = 0.88;
            } else if !q_tokens.is_empty() {
                let matched = q_tokens
                    .iter()
                    .filter(|t| name.contains(**t) || placeholder.contains(**t))
                    .count();
                if matched > 0 {
                    score = 0.72 * (matched as f32 / q_tokens.len() as f32);
                }
            }

            if score > 0.0 && role_hint.is_none() && el.role == ElementRole::Button {
                score += 0.03;
            }

            if score >= 0.65 {
                if best.is_none_or(|(_, b)| score > b) {
                    best = Some((el, score.min(1.0)));
                }
            }
        }
        best
    }

    /// Compact representation for lean (~400-token) System-2 planner prompts.
    pub fn to_lean_prompt_table(&self, max_items: usize) -> String {
        let mut out = format!("APP: {} | WIN: {}", self.app_name, self.window_title);
        if let Some(url) = &self.url {
            out.push_str(&format!(" | URL: {url}"));
        }
        out.push('\n');
        for el in self.elements.iter().filter(|e| e.visible).take(max_items) {
            out.push_str(&el.safe_summary_line());
            out.push('\n');
        }
        out
    }

    /// Structural fingerprint of interactive UI state (used with TileDiffer to suppress animated banners).
    pub fn structural_fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mix = |acc: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *acc ^= b as u64;
                *acc = acc.wrapping_mul(0x100000001b3);
            }
        };
        mix(&mut h, self.app_name.as_bytes());
        mix(&mut h, self.window_title.as_bytes());
        if let Some(u) = &self.url {
            mix(&mut h, u.as_bytes());
        }
        for el in &self.elements {
            mix(&mut h, &el.id.to_le_bytes());
            mix(&mut h, &[el.role as u8, el.enabled as u8, el.focused as u8, el.visible as u8]);
            if let Some(t) = el.toggle_state {
                mix(&mut h, &[t as u8]);
            }
            mix(&mut h, el.label.as_bytes());
            if !el.is_secure {
                mix(&mut h, el.value.as_bytes());
            }
        }
        h
    }
}
