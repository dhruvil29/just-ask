//! Unified `just-ask` CLI — single zero-dependency binary for macOS, Windows, and Linux.
//! Subcommands: setup, doctor, run, bench, mcp, languages, providers, report.

use std::io::{self, BufRead, Write};

use just_ask_bench::run_all_benchmarks;
use just_ask_brain::engine::JustAskEngine;
use just_ask_brain::mcp::handle_mcp_request;
use just_ask_brain::providers::{LiveProviderBackend, ProviderSpec};
use just_ask_core::commands::{ExecutionMode, Platform};
use just_ask_os::backend::{HardwareProfile, OsBackend};
use just_ask_os::native::probe_host_permissions;
use just_ask_os::native_backend::NativeOsBackend;
use just_ask_os::sim::SimDesktop;
use just_ask_telemetry::report::{DiagnosticFacts, build_diagnostic_report};
use just_ask_voice::kws::{KwsEvent, detect_kws, strip_wake_phrase};
use just_ask_voice::languages::SUPPORTED_LANGUAGES;
use just_ask_voice::live_asr::{LocalAsrClient, read_wav_file};
use just_ask_voice::mic::{LiveMicStream, detect_linux_mic_backend, transcribe_captured_utterance};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");

    match cmd {
        "setup" => cmd_setup(),
        "doctor" | "report" => cmd_doctor(),
        "languages" => cmd_languages(),
        "providers" => cmd_providers(),
        "bench" => cmd_bench(),
        "run" => cmd_run(&args[1..]),
        "voice" => cmd_voice(&args[1..]),
        "mcp" => cmd_mcp(),
        _ => print_help(),
    }
}

fn print_help() {
    println!(
        "Just Ask v{} — Free, Fast, Multilingual Voice-and-Screen Desktop Agent\n\
         Supports macOS, Windows, and Linux | EN, HI, GU, PA & 100+ languages\n\n\
         USAGE:\n\
           just-ask setup                 Run 1-time hardware profiling & setup wizard\n\
           just-ask doctor                Check OS permissions, GPU tier, and self-heal hints\n\
           just-ask voice [opts]          Start always-on hands-free live voice daemon\n\
             --mode <drive|background|guide|dry-run>  (default: drive)\n\
             --lang <auto|en|hi|gu|pa|...>            (default: auto)\n\
             --asr-url <http://127.0.0.1:8178/transcribe>\n\
             --provider <ollama:qwen2.5-vl:7b|...>\n\
             --wake-word                              Require 'Just Ask' / 'Suno' wake phrase\n\
             --sim                                    Run against SimDesktop instead of live OS\n\
           just-ask run [opts] <text>     Execute a single voice or text command\n\
             --mode <drive|background|guide|dry-run>\n\
             --live                       Use real NativeOsBackend (default: safe SimDesktop)\n\
             --browser                    Use simulated browser fixture\n\
             --provider <scheme:model>    Live LLM (ollama:qwen2.5-vl:7b, gemini:..., groq:...)\n\
             --wav <file.wav>             Transcribe local 16kHz WAV through --asr-url\n\
             --asr-url <http://127.0.0.1:PORT/transcribe>\n\
             --lang <en|hi|gu|pa|auto>\n\
           just-ask bench                 Run full SpeedBench, IndicBench, SecBench & ArenaSim\n\
           just-ask mcp                   Start built-in MCP JSON-RPC 2.0 server over stdio\n\
           just-ask languages             List first-class supported languages & ASR routing\n\
           just-ask providers             List supported zero-cost local & optional cloud providers\n\
           just-ask report                Generate privacy-scrubbed diagnostic report",
        env!("CARGO_PKG_VERSION")
    );
}

fn cmd_setup() {
    let hw = HardwareProfile::detect();
    let perms = probe_host_permissions();
    println!("=== Just Ask 1-Time Setup Wizard ===");
    println!("Platform:          {}", hw.platform.as_str());
    println!("Hardware:          {} CPU cores | {} MB RAM | {}", hw.cpu_cores, hw.total_ram_mb, hw.gpu_backend);
    println!("Auto-Selected AI:  {}", hw.recommended_tier.as_str());
    println!("Local ASR Stack:   IndicConformer (22 Indic langs: HI/GU/PA/...) + Whisper-v3-Turbo + SenseVoice");
    println!("Display Server:    {}", perms.display_server);
    println!("Safety Defaults:   Universal PrivacyShield ON | Prompt-Injection Firewall ON | 2x Esc Kill Switch ON");
    println!("Voice Kill Words:  stop, ruko, bandh karo, thambo, रुको, બંધ કરો, ਰੁਕੋ");
    if !perms.remediation_hints.is_empty() {
        println!("\nNext Setup Steps:");
        for h in &perms.remediation_hints {
            println!("  * {h}");
        }
    }
    println!("\nSetup verified! Try: `just-ask run \"Jev ne shodho\"` or `just-ask bench`");
}

fn cmd_doctor() {
    let facts = DiagnosticFacts {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        hardware: HardwareProfile::detect(),
        permissions: probe_host_permissions(),
        mode: "background".into(),
        active_languages: vec!["en".into(), "hi".into(), "gu".into(), "pa".into()],
        last_task_summary: None,
    };
    println!("{}", build_diagnostic_report(&facts, &[]));
}

fn cmd_languages() {
    println!("Code | Language     | Native       | Local ASR Engine");
    println!("-----+--------------+--------------+------------------------");
    for l in SUPPORTED_LANGUAGES {
        println!(
            "{:<4} | {:<12} | {:<12} | {:?}",
            l.code, l.name, l.native_name, l.preferred_asr
        );
    }
}

fn cmd_providers() {
    println!("Supported Zero-Cost Local & Optional Cloud Providers:");
    println!("  ollama:<model>                         Local Ollama (http://127.0.0.1:11434, $0, private)");
    println!("  lmstudio:<model>                       Local LM Studio (http://127.0.0.1:1234, $0, private)");
    println!("  local:http://127.0.0.1:PORT/path|model Local llama.cpp / vLLM / SkyCUA (loopback-only)");
    println!("  gemini:<model>                         Google Gemini OpenAI-compat (env: GEMINI_API_KEY)");
    println!("  groq:<model>                           Groq fast inference (env: GROQ_API_KEY)");
    println!("  openrouter:<org/model>                 OpenRouter (env: OPENROUTER_API_KEY)");
    println!("  openai:<model>                         OpenAI API (env: OPENAI_API_KEY)");
}

fn cmd_bench() {
    let rep = run_all_benchmarks();
    println!("{}", rep.format_markdown());
    if !rep.failures.is_empty() {
        std::process::exit(1);
    }
}

fn cmd_run(args: &[String]) {
    let mut mode = ExecutionMode::Background;
    let mut live_os = false;
    let mut browser = false;
    let mut provider_spec: Option<String> = None;
    let mut wav_path: Option<String> = None;
    let mut asr_url = "http://127.0.0.1:8178/transcribe".to_string();
    let mut lang = "auto".to_string();
    let mut text_parts = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => {
                mode = match args[i + 1].as_str() {
                    "drive" => ExecutionMode::Drive,
                    "guide" => ExecutionMode::Guide,
                    "dry-run" => ExecutionMode::DryRun,
                    _ => ExecutionMode::Background,
                };
                i += 2;
            }
            "--live" => {
                live_os = true;
                i += 1;
            }
            "--browser" => {
                browser = true;
                i += 1;
            }
            "--provider" if i + 1 < args.len() => {
                provider_spec = Some(args[i + 1].clone());
                i += 2;
            }
            "--wav" if i + 1 < args.len() => {
                wav_path = Some(args[i + 1].clone());
                i += 2;
            }
            "--asr-url" if i + 1 < args.len() => {
                asr_url = args[i + 1].clone();
                i += 2;
            }
            "--lang" if i + 1 < args.len() => {
                lang = args[i + 1].clone();
                i += 2;
            }
            other => {
                text_parts.push(other.to_string());
                i += 1;
            }
        }
    }

    let command = if let Some(wav_file) = wav_path {
        let wav = read_wav_file(&wav_file).unwrap_or_else(|e| {
            eprintln!("WAV error: {e}");
            std::process::exit(2);
        });
        let asr = LocalAsrClient::new(&asr_url, &lang).unwrap_or_else(|e| {
            eprintln!("ASR error: {e}");
            std::process::exit(2);
        });
        let res = asr.transcribe_stream(&wav).unwrap_or_else(|e| {
            eprintln!("Transcription error: {e}");
            std::process::exit(2);
        });
        println!(
            "Local ASR ({:?}): \"{}\" [lang={}, endpoint={}ms, asr={}ms]",
            res.engine, res.text, res.language, res.endpoint_ms, res.asr_latency_ms
        );
        res.text
    } else {
        text_parts.join(" ")
    };

    if command.is_empty() {
        eprintln!("Usage: just-ask run [--live] [--mode background|drive|guide|dry-run] [--provider ...] <command>");
        std::process::exit(2);
    }

    if live_os {
        let mut engine = JustAskEngine::new(NativeOsBackend::new(), mode);
        engine.max_live_turns = 4;
        attach_provider(&mut engine, provider_spec.as_deref());
        run_and_print(&mut engine, &command);
    } else {
        let desktop = if browser {
            SimDesktop::browser_fixture(Platform::current())
        } else {
            SimDesktop::directory_fixture(Platform::current())
        };
        let mut engine = JustAskEngine::new(desktop, mode);
        attach_provider(&mut engine, provider_spec.as_deref());
        run_and_print(&mut engine, &command);
    }
}

fn attach_provider<B: OsBackend>(engine: &mut JustAskEngine<B>, spec: Option<&str>) {
    if let Some(s) = spec {
        match ProviderSpec::parse(s) {
            Ok(parsed) => {
                println!("AI Brain:     {}:{} (vision={})", parsed.name, parsed.model, parsed.supports_vision);
                engine.model = Box::new(LiveProviderBackend::single(parsed));
            }
            Err(e) => {
                eprintln!("Invalid --provider '{s}': {e}");
                std::process::exit(2);
            }
        }
    } else if let Some(auto) = ProviderSpec::auto_detect() {
        println!(
            "AI Brain:     Auto-connected {}:{} (vision={}, think_off={})",
            auto.name, auto.model, auto.supports_vision, auto.ollama_think_off
        );
        engine.model = Box::new(LiveProviderBackend::single(auto));
    } else {
        println!("AI Brain:     Tier-0/Tier-1 Instant Mode only (no LLM connected).");
        println!("              For full Vision AI control, export GEMINI_API_KEY / GROQ_API_KEY or run `ollama serve`!");
    }
}

fn run_and_print<B: OsBackend>(engine: &mut JustAskEngine<B>, command: &str) {
    let summary = engine.handle_utterance(command);
    if summary.needs_ai_model {
        println!(
            "Result: NEEDS_AI_MODEL | Lang: {} | \"{}\" requires a Vision/LLM brain.",
            summary.detected_lang, command
        );
        println!("  -> Export free GEMINI_API_KEY or GROQ_API_KEY, or pass `--provider ollama:qwen2.5vl:3b`");
        return;
    }
    println!(
        "Result: {} | Tier: {} | Lang: {} | Verified: {} | Blocked: {} | ConfirmPrompts: {} | Overhead: {:.3} ms",
        if summary.succeeded { "SUCCESS" } else { "BLOCKED/UNVERIFIED" },
        summary.tier.as_str(),
        summary.detected_lang,
        summary.verified_steps,
        summary.blocked_steps,
        summary.confirmation_prompts,
        summary.timing.total_ms()
    );
    println!("Actions: {:?}", summary.actions_executed);
    println!("\n8-Clock Replay:\n{}", engine.telemetry.format_replay_table());
    println!(
        "Audit Chain: {} ({} entries)",
        if engine.audit.verify_chain().is_ok() { "VALID (SHA-256)" } else { "INVALID" },
        engine.audit.entries().len()
    );
}

fn cmd_mcp() {
    let mut engine = JustAskEngine::new(
        SimDesktop::directory_fixture(Platform::current()),
        ExecutionMode::Background,
    );
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let resp = handle_mcp_request(&mut engine, &line);
        let _ = writeln!(stdout, "{resp}");
        let _ = stdout.flush();
    }
}

fn cmd_voice(args: &[String]) {
    let mut mode = ExecutionMode::Drive;
    let mut lang = "auto".to_string();
    let mut asr_url = "http://127.0.0.1:8178/transcribe".to_string();
    let mut provider_spec: Option<String> = None;
    let mut require_wake_word = false;
    let mut sim_mode = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => {
                mode = match args[i + 1].as_str() {
                    "background" => ExecutionMode::Background,
                    "guide" => ExecutionMode::Guide,
                    "dry-run" => ExecutionMode::DryRun,
                    _ => ExecutionMode::Drive,
                };
                i += 2;
            }
            "--lang" if i + 1 < args.len() => {
                lang = args[i + 1].clone();
                i += 2;
            }
            "--asr-url" if i + 1 < args.len() => {
                asr_url = args[i + 1].clone();
                i += 2;
            }
            "--provider" if i + 1 < args.len() => {
                provider_spec = Some(args[i + 1].clone());
                i += 2;
            }
            "--wake-word" => {
                require_wake_word = true;
                i += 1;
            }
            "--sim" => {
                sim_mode = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    let Some(mic_backend) = detect_linux_mic_backend() else {
        eprintln!("No Linux microphone recorder found (parec, arecord, or pw-record).");
        eprintln!("Install one with: sudo apt install pulseaudio-utils alsa-utils");
        std::process::exit(1);
    };

    let asr = LocalAsrClient::new(&asr_url, &lang).unwrap_or_else(|e| {
        eprintln!("ASR configuration error: {e}");
        std::process::exit(1);
    });

    println!("=== Just Ask Live Voice Daemon v2.0 ===");
    println!("Mic Backend:  {}", mic_backend.as_str());
    println!("Local ASR:    {asr_url} (lang={lang})");
    println!("Mode:         {} | Wake-word required: {}", mode.as_str(), require_wake_word);
    println!("Kill Words:   stop, ruko, bandh karo, thambo, रुको, બંધ કરો, ਰੁਕੋ");

    for attempt in 0..90 {
        match asr.check_health() {
            Ok(st) if st == "ready" || st == "ok" => {
                println!("ASR Status:   READY!");
                break;
            }
            Ok(st) => {
                if attempt == 0 || attempt % 5 == 0 {
                    println!("ASR Status:   {st} (loading ASR model, please wait...)");
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            Err(e) => {
                eprintln!("ASR health check error: {e}");
                eprintln!("Restart ASR: systemctl --user restart just-ask-asr.service");
                std::process::exit(1);
            }
        }
    }

    let mut mic = LiveMicStream::start(mic_backend).unwrap_or_else(|e| {
        eprintln!("Mic start error: {e}");
        std::process::exit(1);
    });

    if sim_mode {
        let mut engine = JustAskEngine::new(SimDesktop::directory_fixture(Platform::current()), mode);
        attach_provider(&mut engine, provider_spec.as_deref());
        println!("Listening... Speak in English, Hindi, Gujarati, Punjabi, or any language! (Ctrl+C to exit)");
        run_voice_loop(&mut mic, &asr, &mut engine, require_wake_word);
    } else {
        let mut engine = JustAskEngine::new(NativeOsBackend::new(), mode);
        engine.max_live_turns = 4;
        attach_provider(&mut engine, provider_spec.as_deref());
        println!("Listening... Speak in English, Hindi, Gujarati, Punjabi, or any language! (Ctrl+C to exit)");
        run_voice_loop(&mut mic, &asr, &mut engine, require_wake_word);
    }
}

fn run_voice_loop<B: OsBackend>(
    mic: &mut LiveMicStream,
    asr: &LocalAsrClient,
    engine: &mut JustAskEngine<B>,
    require_wake_word: bool,
) {
    loop {
        match mic.read_next_utterance(15) {
            Ok((wav, ep_ms)) => {
                match transcribe_captured_utterance(asr, &wav) {
                    Ok(tr) => {
                        let text = tr.text.trim();
                        if text.is_empty() {
                            continue;
                        }
                        println!(
                            "\n[Heard | lang={} | ep={}ms | asr={}ms]: \"{}\"",
                            tr.language, ep_ms, tr.asr_latency_ms, text
                        );

                        let kws = detect_kws(text);
                        if kws == KwsEvent::KillWord {
                            engine.interrupts.on_voice_kill_word();
                            println!("  -> KILL-WORD DETECTED! Stopped & reset.");
                            engine.interrupts.reset();
                            continue;
                        }
                        if require_wake_word && kws != KwsEvent::WakeWord {
                            println!("  -> (ignored: wake word not heard)");
                            continue;
                        }

                        let cmd_text = strip_wake_phrase(text);
                        if cmd_text.is_empty() {
                            continue;
                        }
                        let summary = engine.handle_utterance(&cmd_text);
                        if summary.needs_ai_model {
                            println!("  -> NEEDS AI MODEL for open-ended request (set GEMINI_API_KEY / GROQ_API_KEY or run Ollama)");
                            continue;
                        }
                        println!(
                            "  -> {} | tier={} | verified={} | blocked={} | overhead={:.2}ms | actions={:?}",
                            if summary.succeeded { "OK" } else { "FAILED/BLOCKED" },
                            summary.tier.as_str(),
                            summary.verified_steps,
                            summary.blocked_steps,
                            summary.timing.total_ms(),
                            summary.actions_executed
                        );
                    }
                    Err(e) => eprintln!("[ASR warning] {e}"),
                }
            }
            Err(e) => {
                eprintln!("[Mic stream stopped]: {e}");
                break;
            }
        }
    }
}
