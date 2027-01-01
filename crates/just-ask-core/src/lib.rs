pub mod commands;
pub mod frame;
pub mod json;
pub mod memory;
pub mod png;
pub mod settings;
pub mod sha256;
pub mod ui_graph;

#[cfg(test)]
mod tests {
    use super::commands::{Action, ScrollDirection, parse_action_block, parse_action_line};
    use super::frame::{FrameBuffer, FrameGateDecision, TileDiffer};
    use super::json::JsonValue;
    use super::memory::{InteractionEpisode, RollingMemory};
    use super::sha256::sha256_hex;
    use super::ui_graph::{ElementRole, Rect, ToggleState, UiElement, UiGraph};

    #[test]
    fn sha256_matches_nist_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn json_roundtrip_unicode_indic() {
        let mut obj = JsonValue::object();
        obj.insert("hi", "नीचे स्क्रॉल करो");
        obj.insert("gu", "નીચે સ્ક્રોલ કરો");
        obj.insert("pa", "ਥੱਲੇ ਸਕ੍ਰੋਲ ਕਰੋ");
        obj.insert("latency_ms", 8.5);
        obj.insert("ok", true);
        let raw = obj.to_json_string();
        let parsed = JsonValue::parse(&raw).expect("valid json");
        assert_eq!(parsed.get("gu").and_then(JsonValue::as_str), Some("નીચે સ્ક્રોલ કરો"));
        assert_eq!(parsed.get("pa").and_then(JsonValue::as_str), Some("ਥੱਲੇ ਸਕ੍ਰੋਲ ਕਰੋ"));
        assert_eq!(parsed.get("latency_ms").and_then(JsonValue::as_f64), Some(8.5));
    }

    #[test]
    fn parser_recovers_from_local_llm_xml_tool_call() {
        // Directly fixes Freefall issue #3721
        let block = "```\n<tool_call>type #1 \"Jev\"</tool_call>\n<tool_call>press #2</tool_call>\n```";
        let actions = parse_action_block(block);
        assert_eq!(actions.len(), 2);
        assert_eq!(
            actions[0],
            Action::ElType {
                id: 1,
                text: "Jev".into()
            }
        );
        assert_eq!(actions[1], Action::ElPress { id: 2 });
    }

    #[test]
    fn guide_mode_hardcoded_refuses_mutating_actions() {
        assert!(!Action::Click { x: 10, y: 10, right: false }.allowed_in_guide());
        assert!(!Action::OpenTarget { target: "Safari".into() }.allowed_in_guide());
        assert!(!Action::ElPress { id: 1 }.allowed_in_guide());
        assert!(Action::PointEl { id: 1, label: "Click here".into() }.allowed_in_guide());
        assert!(Action::Circle { x: 100, y: 100, radius: 24, label: "Layer mask".into() }.allowed_in_guide());
    }

    #[test]
    fn ui_graph_distinguishes_address_bar_from_email_field() {
        // Directly fixes Freefall #3730, #3712, #3728
        let mut email = UiElement::new(1, ElementRole::EmailField, "Email address", Rect::new(10, 10, 200, 30));
        email.placeholder = "Enter email address".into();
        let addr = UiElement::new(2, ElementRole::AddressBar, "Address and search bar", Rect::new(10, 50, 500, 30));
        let mut toggle = UiElement::new(3, ElementRole::ToggleSwitch, "Dark Mode", Rect::new(10, 90, 60, 24));
        toggle.toggle_state = Some(ToggleState::On);
        let mut disabled_apply = UiElement::new(4, ElementRole::Button, "Apply", Rect::new(10, 130, 80, 30));
        disabled_apply.enabled = false;

        let graph = UiGraph {
            app_name: "Chrome".into(),
            process_id: 100,
            process_start_ns: 1,
            window_title: "Settings".into(),
            url: Some("https://example.com".into()),
            is_browser: true,
            elements: vec![email, addr, toggle, disabled_apply],
            timestamp_ms: 100,
        };

        assert_eq!(graph.address_bar().map(|e| e.id), Some(2));
        // Disabled Apply button is NOT matched as clickable target
        assert!(graph.resolve_target("Apply", None).is_none());
        // Toggle state is explicitly included in lean prompt
        let table = graph.to_lean_prompt_table(10);
        assert!(table.contains("[ON]"));
        assert!(table.contains("[DISABLED]"));
    }

    #[test]
    fn tile_differ_suppresses_animated_banner_and_blank_frames() {
        let mut differ = TileDiffer::new();
        let blank = FrameBuffer::blank(320, 240, 1, 1);
        assert_eq!(differ.evaluate(&blank, 42, false), FrameGateDecision::DropBlankFrame);

        let mut f1 = FrameBuffer::blank(320, 240, 2, 2);
        f1.fill_rect(Rect::new(0, 0, 320, 240), [240, 240, 240]);
        assert!(matches!(
            differ.evaluate(&f1, 42, false),
            FrameGateDecision::Forward { .. }
        ));

        // Animate only the top-left banner repeatedly with identical UI fingerprint
        let mut suppressed = false;
        for step in 0..5u8 {
            let mut f = f1.clone();
            f.fill_rect(Rect::new(0, 0, 40, 20), [step.wrapping_mul(50), 10, 20]);
            if matches!(
                differ.evaluate(&f, 42, false),
                FrameGateDecision::DropAnimatedBanner { .. }
            ) {
                suppressed = true;
            }
        }
        assert!(suppressed, "animated banner should be suppressed after churn threshold");
    }

    #[test]
    fn rolling_memory_recalls_old_episodes_and_macros() {
        let mut mem = RollingMemory::new(2);
        mem.remember_fact("preferred_mail", "Apple Mail");
        for step in 0..6u32 {
            mem.record(InteractionEpisode {
                step,
                timestamp_ms: step as u64 * 1000,
                user_goal: if step == 0 {
                    "Find invoice #8821".into()
                } else {
                    format!("Routine step {step}")
                },
                app_name: "Browser".into(),
                action_summary: format!("click step {step}"),
                verified: true,
                raw_observation: if step == 0 {
                    "Invoice 8821 total is $420".into()
                } else {
                    "ok".into()
                },
            });
        }
        let ctx = mem.build_compact_context("What was invoice 8821 total?");
        assert!(ctx.contains("Invoice 8821 total is $420"));
        assert!(ctx.contains("preferred_mail=Apple Mail"));

        mem.learn_macro(
            "morning check",
            "Chrome",
            vec![Action::Scroll {
                direction: ScrollDirection::Down,
                amount: 3,
            }],
        );
        assert!(mem.lookup_macro("Morning Check").is_some());
    }

    #[test]
    fn scroll_action_parses_cleanly() {
        let act = parse_action_line("scroll down 5").unwrap().unwrap();
        assert_eq!(
            act,
            Action::Scroll {
                direction: ScrollDirection::Down,
                amount: 5
            }
        );
    }

    #[test]
    fn png_encoder_produces_valid_png_and_data_uri() {
        let mut fb = FrameBuffer::blank(1280, 720, 1, 100);
        fb.fill_rect(Rect::new(100, 100, 300, 200), [40, 120, 220]);
        let png = super::png::encode_frame_png(&fb, 640);
        assert!(png.len() > 64);
        assert!(png.len() < 30_000, "expected RFC 1951 DEFLATE compression < 30KB, got {} bytes", png.len());
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10], "valid PNG magic header");
        // Verify downscaled width in IHDR chunk (bytes 16..20 big-endian)
        let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        assert_eq!(w, 640);
        assert_eq!(h, 360);

        // Verify valid RFC 1951 zlib stream using Python zlib when python3 is present
        let tmp = std::env::temp_dir().join("just-ask-png-verify.png");
        std::fs::write(&tmp, &png).unwrap();
        let py = std::process::Command::new("python3")
            .args([
                "-c",
                "import struct, zlib, sys; d=open(sys.argv[1],'rb').read(); assert d[:8]==b'\\x89PNG\\r\\n\\x1a\\n'; i=8; idat=b'';\n\
while i<len(d): n=struct.unpack('>I',d[i:i+4])[0]; t=d[i+4:i+8]; c=d[i+8:i+8+n]; assert (zlib.crc32(t+c)&0xffffffff)==struct.unpack('>I',d[i+8+n:i+12+n])[0]; idat+=c if t==b'IDAT' else b''; i+=12+n\n\
raw=zlib.decompress(idat); assert len(raw)==360*(640*3+1)",
                tmp.to_str().unwrap(),
            ])
            .status();
        let _ = std::fs::remove_file(&tmp);
        if let Ok(st) = py {
            assert!(st.success(), "Python zlib + CRC32 PNG verification failed!");
        }

        let uri = super::png::frame_to_data_uri(&fb, 320);
        assert!(uri.starts_with("data:image/png;base64,"));
        assert!(uri.len() > 120);
    }

    #[test]
    fn user_settings_roundtrip_json() {
        let mut s = super::settings::UserSettings::default();
        s.cursor_color = "#FF2E93".into();
        s.cursor_style = "crosshair".into();
        s.cursor_size = 44;
        s.language = "gu".into();
        s.wake_word = true;
        let raw = s.to_json_string();
        let parsed = super::settings::UserSettings::from_json_str(&raw).expect("valid settings json");
        assert_eq!(parsed, s);
    }
}
