//! Built-in Model Context Protocol (MCP) JSON-RPC 2.0 Server (Subsystem F3).
//! Allows external AI coding agents (Claude Code, Cursor, Codex, Antigravity) to
//! observe the screen and execute voice/desktop tasks through Just Ask's SafetyGate.

use just_ask_core::json::JsonValue;
use just_ask_os::backend::OsBackend;

use crate::engine::JustAskEngine;

/// Handles a single JSON-RPC 2.0 MCP request line and returns a JSON-RPC 2.0 response string.
pub fn handle_mcp_request<B: OsBackend>(engine: &mut JustAskEngine<B>, raw_json: &str) -> String {
    let req = match JsonValue::parse(raw_json) {
        Ok(v) => v,
        Err(e) => return rpc_error(JsonValue::Null, -32700, &e.to_string()),
    };

    let id = req.get("id").cloned().unwrap_or(JsonValue::Null);
    let method = req
        .get("method")
        .and_then(JsonValue::as_str)
        .unwrap_or("");

    match method {
        "initialize" => {
            let mut result = JsonValue::object();
            result.insert("protocolVersion", "2025-11-25");
            let mut info = JsonValue::object();
            info.insert("name", "just-ask-mcp");
            info.insert("version", env!("CARGO_PKG_VERSION"));
            result.insert("serverInfo", info);
            let mut caps = JsonValue::object();
            caps.insert("tools", JsonValue::object());
            result.insert("capabilities", caps);
            rpc_ok(id, result)
        }
        "tools/list" => {
            let tools = vec![
                tool_def("just_ask_observe", "Returns the redacted UI Accessibility graph and prompt-injection scan."),
                tool_def("just_ask_run", "Runs a natural-language desktop command in ANY language through Just Ask's 4-tier brain and SafetyGate."),
                tool_def("just_ask_audit_status", "Verifies the tamper-evident SHA-256 audit chain and returns entry count."),
            ];
            let mut result = JsonValue::object();
            result.insert("tools", tools);
            rpc_ok(id, result)
        }
        "tools/call" => {
            let params = req.get("params");
            let name = params
                .and_then(|p| p.get("name"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            let args = params.and_then(|p| p.get("arguments"));

            match name {
                "just_ask_observe" => {
                    let ui = engine.os.snapshot_ui_graph();
                    let pi = engine.firewall.scan_ui_graph(&ui);
                    let mut text = ui.to_lean_prompt_table(40);
                    text.push_str(&format!("PROMPT_INJECTION_DETECTED={}\n", pi.detected));
                    rpc_tool_text(id, &text, false)
                }
                "just_ask_run" => {
                    let command = args
                        .and_then(|a| a.get("command"))
                        .and_then(JsonValue::as_str)
                        .unwrap_or("");
                    if command.is_empty() {
                        return rpc_tool_text(id, "missing 'command' argument", true);
                    }
                    let summary = engine.handle_utterance(command);
                    let msg = format!(
                        "ok={} tier={} lang={} verified={} blocked={} confirm_prompts={} total_ms={:.2}",
                        summary.succeeded,
                        summary.tier.as_str(),
                        summary.detected_lang,
                        summary.verified_steps,
                        summary.blocked_steps,
                        summary.confirmation_prompts,
                        summary.timing.total_ms()
                    );
                    rpc_tool_text(id, &msg, !summary.succeeded)
                }
                "just_ask_audit_status" => {
                    let status = match engine.audit.verify_chain() {
                        Ok(()) => format!("VALID ({} entries)", engine.audit.entries().len()),
                        Err(e) => format!("INVALID: {e}"),
                    };
                    rpc_tool_text(id, &status, false)
                }
                _ => rpc_error(id, -32601, &format!("unknown tool '{name}'")),
            }
        }
        _ => rpc_error(id, -32601, &format!("method not found: '{method}'")),
    }
}

fn tool_def(name: &str, desc: &str) -> JsonValue {
    let mut t = JsonValue::object();
    t.insert("name", name);
    t.insert("description", desc);
    t
}

fn rpc_ok(id: JsonValue, result: JsonValue) -> String {
    let mut out = JsonValue::object();
    out.insert("jsonrpc", "2.0");
    out.insert("id", id);
    out.insert("result", result);
    out.to_json_string()
}

fn rpc_tool_text(id: JsonValue, text: &str, is_error: bool) -> String {
    let mut item = JsonValue::object();
    item.insert("type", "text");
    item.insert("text", text);
    let mut res = JsonValue::object();
    res.insert("content", vec![item]);
    res.insert("isError", is_error);
    rpc_ok(id, res)
}

fn rpc_error(id: JsonValue, code: i64, message: &str) -> String {
    let mut err = JsonValue::object();
    err.insert("code", code);
    err.insert("message", message);
    let mut out = JsonValue::object();
    out.insert("jsonrpc", "2.0");
    out.insert("id", id);
    out.insert("error", err);
    out.to_json_string()
}
