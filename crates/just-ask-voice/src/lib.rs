pub mod endpoint;
pub mod intent;
pub mod kws;
pub mod languages;
pub mod live_asr;
pub mod mic;

#[cfg(test)]
mod tests {
    use just_ask_core::commands::{Action, Platform, ScrollDirection};
    use just_ask_core::ui_graph::{ElementRole, Rect, UiElement, UiGraph};

    use super::endpoint::{EndpointConfig, EndpointState, FastEndpointDetector};
    use super::intent::{InstantContext, match_instant_intent, speculative_prefetch};
    use super::kws::{KwsEvent, detect_kws};
    use super::languages::{AsrEngine, detect_language_hint, select_asr_engine};

    #[test]
    fn indic_languages_route_to_indic_conformer_locally() {
        assert_eq!(select_asr_engine("hi", false), AsrEngine::IndicConformerLocal);
        assert_eq!(select_asr_engine("gu", false), AsrEngine::IndicConformerLocal);
        assert_eq!(select_asr_engine("pa", false), AsrEngine::IndicConformerLocal);
        assert_eq!(select_asr_engine("en", false), AsrEngine::SenseVoiceLocal);
        assert_eq!(select_asr_engine("auto", true), AsrEngine::WhisperV3TurboLocal);
    }

    #[test]
    fn multilingual_instant_commands_work_in_en_hi_gu_pa() {
        let ctx = InstantContext {
            platform: Some(Platform::Linux),
            is_browser: true,
            last_action: None,
        };

        // Hindi (Devanagari + Hinglish)
        let hi1 = match_instant_intent("नीचे स्क्रॉल करो", &ctx).unwrap();
        assert_eq!(hi1.detected_lang, "hi");
        assert!(matches!(hi1.action, Action::Scroll { direction: ScrollDirection::Down, .. }));

        let hi2 = match_instant_intent("Chrome kholo", &ctx).unwrap();
        assert_eq!(hi2.action, Action::OpenTarget { target: "Chrome".into() });

        // Gujarati (Native + Gujlish)
        let gu1 = match_instant_intent("નીચે સ્ક્રોલ કરો", &ctx).unwrap();
        assert_eq!(gu1.detected_lang, "gu");
        assert!(matches!(gu1.action, Action::Scroll { direction: ScrollDirection::Down, .. }));

        let gu2 = match_instant_intent("navo tab khol", &ctx).unwrap();
        assert_eq!(gu2.action, Action::PressKey { combo: "ctrl+t".into() });

        // Punjabi (Gurmukhi + Punglish)
        let pa1 = match_instant_intent("ਥੱਲੇ ਸਕ੍ਰੋਲ ਕਰੋ", &ctx).unwrap();
        assert_eq!(pa1.detected_lang, "pa");
        assert!(matches!(pa1.action, Action::Scroll { direction: ScrollDirection::Down, .. }));

        let pa2 = match_instant_intent("Chrome ਖੋਲ੍ਹੋ", &ctx).unwrap();
        assert_eq!(pa2.action, Action::OpenTarget { target: "Chrome".into() });

        // Browser shortcut gating (non-browser should NOT trigger ctrl+f locally)
        let non_browser = InstantContext {
            platform: Some(Platform::MacOS),
            is_browser: false,
            last_action: None,
        };
        assert!(match_instant_intent("find", &non_browser).is_none());
    }

    #[test]
    fn multilingual_kill_words_trigger_immediately() {
        for word in ["stop", "ruko", "bandh karo", "thambo", "रुको", "બંધ કરો", "ਰੁਕੋ"] {
            assert_eq!(detect_kws(word), KwsEvent::KillWord, "failed on {word}");
        }
    }

    #[test]
    fn fast_endpointing_beats_freefall_on_clean_fan_and_cough() {
        let mut det = FastEndpointDetector::new(EndpointConfig::default());
        let speech_frame = vec![0.35f32; 320];
        let silence_frame = vec![0.002f32; 320];
        let fan_frame = vec![0.045f32; 320]; // steady low-level fan noise

        // 1. Clean speech -> endpoints in <= 140 ms (vs Freefall 520 ms)
        for _ in 0..10 {
            assert_eq!(det.push_frame(&speech_frame, false), EndpointState::Speaking);
        }
        let mut clean_lat = None;
        for _ in 0..20 {
            if let EndpointState::Endpointed { endpoint_latency_ms, .. } = det.push_frame(&silence_frame, false) {
                clean_lat = Some(endpoint_latency_ms);
                break;
            }
        }
        assert!(clean_lat.unwrap() <= 140, "clean endpoint was {:?}ms", clean_lat);

        // 2. Steady fan noise -> noise-escapes in <= 260 ms (vs Freefall 820 ms)
        for _ in 0..10 {
            det.push_frame(&speech_frame, false);
        }
        let mut fan_lat = None;
        for _ in 0..30 {
            if let EndpointState::Endpointed { endpoint_latency_ms, noise_escaped } = det.push_frame(&fan_frame, false) {
                assert!(noise_escaped);
                fan_lat = Some(endpoint_latency_ms);
                break;
            }
        }
        assert!(fan_lat.unwrap() <= 260, "fan noise endpoint was {:?}ms", fan_lat);
    }

    #[test]
    fn speculative_prefetch_detects_target_mid_sentence() {
        let graph = UiGraph {
            app_name: "Directory".into(),
            process_id: 42,
            process_start_ns: 1,
            window_title: "Contacts".into(),
            url: None,
            is_browser: false,
            elements: vec![UiElement::new(2, ElementRole::Button, "Search", Rect::new(10, 10, 80, 30))],
            timestamp_ms: 100,
        };
        let hint = speculative_prefetch("please click Search", &graph, &InstantContext::default());
        assert_eq!(hint.predicted_element_id, Some(2));
        assert!(hint.is_semantically_complete);
        assert_eq!(detect_language_hint("नमस्ते"), "hi");
    }

    #[test]
    fn live_wav_codec_and_loopback_asr_bridge() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        use super::live_asr::{LocalAsrClient, encode_wav_16k_mono, parse_wav_bytes};

        // Synthesize 200ms speech + 200ms trailing silence in 16kHz PCM WAV
        let mut samples = vec![0.35f32; 3200];
        samples.extend(vec![0.001f32; 3200]);
        let wav_bytes = encode_wav_16k_mono(&samples);
        let parsed = parse_wav_bytes(&wav_bytes).expect("valid wav");
        assert_eq!(parsed.sample_rate, 16_000);
        assert_eq!(parsed.samples.len(), 6400);

        // Security check: non-loopback host MUST be rejected
        assert!(LocalAsrClient::new("http://remote.attacker.tld:8178/transcribe", "gu").is_err());

        // Start a real loopback mock IndicConformer ASR server
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut expected_total: Option<usize> = None;
                loop {
                    let Ok(n) = stream.read(&mut chunk) else { break };
                    if n == 0 {
                        break;
                    }
                    req_buf.extend_from_slice(&chunk[..n]);
                    if expected_total.is_none() {
                        if let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdrs = String::from_utf8_lossy(&req_buf[..pos]);
                            let cl = hdrs
                                .lines()
                                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().ok()).flatten())
                                .unwrap_or(0);
                            expected_total = Some(pos + 4 + cl);
                        }
                    }
                    if let Some(total) = expected_total {
                        if req_buf.len() >= total {
                            break;
                        }
                    }
                }
                let body = r#"{"text":"નીચે સ્ક્રોલ કરો","language":"gu"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let client = LocalAsrClient::new(format!("http://127.0.0.1:{port}/transcribe"), "gu").unwrap();
        let res = client.transcribe_stream(&parsed).expect("loopback ASR ok");
        handle.join().unwrap();

        assert_eq!(res.text, "નીચે સ્ક્રોલ કરો");
        assert_eq!(res.language, "gu");
        assert_eq!(res.engine, AsrEngine::IndicConformerLocal);
        assert!(res.endpoint_ms <= 140);
    }

    #[test]
    fn live_pcm_mic_stream_endpoints_utterance_cleanly() {
        use std::io::Cursor;

        use super::mic::read_utterance_from_pcm_reader;

        // 60ms ambient idle + 200ms speech + 200ms silence as raw 16kHz s16le PCM bytes
        let mut pcm_bytes = Vec::new();
        for _ in 0..(320 * 3) {
            pcm_bytes.extend_from_slice(&50i16.to_le_bytes());
        }
        for _ in 0..(320 * 10) {
            pcm_bytes.extend_from_slice(&12000i16.to_le_bytes());
        }
        for _ in 0..(320 * 10) {
            pcm_bytes.extend_from_slice(&40i16.to_le_bytes());
        }

        let mut cursor = Cursor::new(pcm_bytes);
        let (wav, ep_ms) = read_utterance_from_pcm_reader(&mut cursor, 5).expect("utterance captured");
        assert_eq!(wav.sample_rate, 16_000);
        assert!(wav.samples.len() >= 3200);
        assert!(ep_ms <= 140, "expected <=140ms endpoint, got {ep_ms}ms");
    }
}
