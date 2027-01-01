//! Ultra-Low-Latency Loopback UDP AI Cursor & Overlay Event Emitter (`127.0.0.1:8179`).
//! Sends fire-and-forget JSON events (< 0.02 ms overhead, zero blocking) whenever Just Ask
//! clicks, types, scrolls, opens apps, or highlights elements in Guide Mode so the visual
//! Desktop App Overlay draws the custom-colored AI Agent Cursor, glide trail, and click ripples!

use std::net::UdpSocket;
use std::sync::OnceLock;

use just_ask_core::json::JsonValue;

pub const CURSOR_HUD_ADDR: &str = "127.0.0.1:8179";

static UDP_SOCKET: OnceLock<Option<UdpSocket>> = OnceLock::new();

fn socket() -> Option<&'static UdpSocket> {
    UDP_SOCKET
        .get_or_init(|| {
            let s = UdpSocket::bind("127.0.0.1:0").ok()?;
            let _ = s.set_nonblocking(true);
            Some(s)
        })
        .as_ref()
}

/// Emits a visual AI cursor event to the local overlay (`127.0.0.1:8179`).
/// Pass `x < 0` / `y < 0` when the action has no fixed screen coordinate (e.g., scroll/open/hotkey).
pub fn emit_cursor_event(
    kind: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    label: &str,
) {
    let Some(sock) = socket() else {
        return;
    };
    let mut obj = JsonValue::object();
    obj.insert("type", "cursor");
    obj.insert("kind", kind);
    obj.insert("x", x as i64);
    obj.insert("y", y as i64);
    obj.insert("w", w as i64);
    obj.insert("h", h as i64);
    obj.insert("label", label);
    let payload = obj.to_json_string();
    let _ = sock.send_to(payload.as_bytes(), CURSOR_HUD_ADDR);
}

/// Emits an agent lifecycle state event (`listening`, `transcribing`, `thinking`, `acting`, `idle`, `killed`)
/// so the Floating HUD Pill and AI Cursor reflect live status immediately.
pub fn emit_hud_state(state: &str, detail: &str) {
    let Some(sock) = socket() else {
        return;
    };
    let mut obj = JsonValue::object();
    obj.insert("type", "state");
    obj.insert("state", state);
    obj.insert("detail", detail);
    let payload = obj.to_json_string();
    let _ = sock.send_to(payload.as_bytes(), CURSOR_HUD_ADDR);
}
