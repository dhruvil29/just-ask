pub mod engine;
pub mod http_client;
pub mod mcp;
pub mod planner;
pub mod providers;

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;

    use just_ask_core::commands::{ExecutionMode, Platform};
    use just_ask_os::sim::SimDesktop;

    use super::engine::JustAskEngine;
    use super::mcp::handle_mcp_request;
    use super::planner::PlanTier;
    use super::providers::{LiveProviderBackend, ProviderSpec};

    #[test]
    fn e2e_multilingual_search_and_audio_visual_and_mcp() {
        let mut engine = JustAskEngine::new(
            SimDesktop::directory_fixture(Platform::MacOS),
            ExecutionMode::Background,
        );

        let res = engine.handle_utterance("Jev ne shodho");
        assert!(res.succeeded);
        assert_eq!(res.tier, PlanTier::Tier1AxGrounded);
        assert_eq!(res.detected_lang, "gu");
        assert_eq!(engine.os.graph.find_by_id(3).unwrap().value, "Results for Jev");

        let res2 = engine.handle_utterance("Dark Mode on karo and apply");
        assert!(res2.succeeded);
        assert!(res2.verified_steps >= 2);

        engine.os.inject_audio_cue("SystemAudio", "Search");
        let res3 = engine.handle_utterance("respond to audio cue");
        assert!(res3.succeeded);
        assert_eq!(res3.tier, PlanTier::Tier2System1Fast);

        assert!(engine.audit.verify_chain().is_ok());

        let mcp_resp = handle_mcp_request(
            &mut engine,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"just_ask_run","arguments":{"command":"નીચે સ્ક્રોલ કરો"}}}"#,
        );
        assert!(mcp_resp.contains("jsonrpc"));
        assert!(mcp_resp.contains("ok=true"));
    }

    #[test]
    fn live_local_http_provider_recovers_from_empty_and_xml_replies() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_srv = Arc::clone(&calls);

        let saw_image_url = Arc::new(AtomicUsize::new(0));
        let saw_img_srv = Arc::clone(&saw_image_url);

        // Spawn a real loopback OpenAI-compatible mock server simulating:
        // Call 1 (System-1 fast): returns empty string -> falls back to System-2
        // Call 2 (System-2 attempt 1): returns empty string (Freefall #3722) -> triggers retry
        // Call 3 (System-2 retry): returns XML-wrapped `<tool_call>` (Freefall #3721) -> parsed cleanly!
        let handle = thread::spawn(move || {
            for _ in 0..3 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 4096];
                    let mut content_len = 0usize;
                    let mut header_end = None;
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                raw.extend_from_slice(&buf[..n]);
                                if header_end.is_none() {
                                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                        header_end = Some(pos + 4);
                                        let hdr = String::from_utf8_lossy(&raw[..pos]);
                                        for line in hdr.lines() {
                                            if let Some((k, v)) = line.split_once(':') {
                                                if k.trim().eq_ignore_ascii_case("content-length") {
                                                    content_len = v.trim().parse().unwrap_or(0);
                                                }
                                            }
                                        }
                                    }
                                }
                                if let Some(he) = header_end {
                                    if raw.len() >= he + content_len {
                                        break;
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let req_str = String::from_utf8_lossy(&raw);
                    if req_str.contains("\"image_url\"") && req_str.contains("data:image/png;base64,") {
                        saw_img_srv.fetch_add(1, Ordering::SeqCst);
                    }
                    let n = calls_srv.fetch_add(1, Ordering::SeqCst);
                    let body = if n < 2 {
                        r#"{"choices":[{"message":{"content":""}}]}"#
                    } else {
                        r#"{"choices":[{"message":{"content":"<tool_call>type #1 \"Dhruvil\"</tool_call>\n<tool_call>press #2</tool_call>"}}]}"#
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let spec = ProviderSpec::parse(&format!(
            "local:http://127.0.0.1:{port}/v1/chat/completions|qwen-local-7b"
        ))
        .expect("valid local spec");

        let mut engine = JustAskEngine::new(
            SimDesktop::directory_fixture(Platform::Linux),
            ExecutionMode::Background,
        );
        engine.model = Box::new(LiveProviderBackend::single(spec));

        // Phrase intentionally bypasses Tier-0/Tier-1 so it hits the live HTTP LLM server
        let summary = engine.handle_utterance("locate contact Dhruvil and display results");
        handle.join().unwrap();

        assert!(summary.succeeded, "expected recovery from empty + XML replies");
        assert_eq!(summary.tier, PlanTier::Tier3System2Deliberative);
        assert_eq!(engine.os.graph.find_by_id(3).unwrap().value, "Results for Dhruvil");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(
            saw_image_url.load(Ordering::SeqCst),
            3,
            "every Vision LLM call must include PrivacyShield-masked PNG image_url"
        );

        // Verify non-loopback `local:` spec is rejected by security guard
        assert!(ProviderSpec::parse("local:http://evil.example.com/v1|m").is_err());
    }

    #[test]
    fn unconfigured_open_ended_goal_reports_needs_ai_model_honestly() {
        let mut engine = JustAskEngine::new(
            SimDesktop::directory_fixture(Platform::Linux),
            ExecutionMode::Drive,
        );
        let summary = engine.handle_utterance("summarize the revenue trends on this chart and draft an email");
        assert!(!summary.succeeded, "must not fake success when no AI model is connected");
        assert!(summary.needs_ai_model);
        assert_eq!(summary.tier, PlanTier::NeedsAiModel);
    }
}
