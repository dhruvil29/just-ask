# Just Ask

**Free, faster, multilingual, zero-trust voice-and-screen desktop AI agent for macOS, Windows, and Linux.**

- **$0 Forever:** Local-first quantized AI default with automatic hardware profiling (optional BYOK/free cloud).
- **1-Time Setup:** Single zero-dependency Rust binary (`scripts/install.sh` for macOS/Linux, `scripts/install.ps1` for Windows).
- **Universal Multilingual Voice:** First-class support for **English, Hindi (Devanagari + Hinglish), Gujarati (Gujarati script + Gujlish), Punjabi (Gurmukhi + Punglish)**, and 100+ languages via local **IndicConformer** + **Whisper-v3-Turbo** / **SenseVoice** routing.
- **Faster Than Skydive & Freefall:** Sub-150 ms adaptive endpointing, < 1 ms multilingual Tier-0 instant commands, < 2 ms Tier-1 AX grounding, System-1/System-2 dual-speed orchestration, lean ~140–380 token prompts, and 16×16 animated-banner suppression.
- **Zero-Trust Security:** On-Screen Prompt-Injection Firewall (OWASP LLM01), Universal PrivacyShield (macOS, Windows, Linux X11 & Wayland + browser password vaults), ReDoS-proof SafetyGate, hover-safe multilingual confirmations, hardware double-`Esc` + voice kill-words (`stop`/`ruko`/`bandh karo`/`thambo`), and tamper-evident SHA-256 hash-chained audit logs.

## Quick Start

```bash
./scripts/install.sh          # macOS & Linux 1-time setup
just-ask setup                # Hardware profile & permission check
just-ask run "Jev ne shodho"  # Gujarati voice/text command
just-ask run "नीचे स्क्रॉल करो" # Hindi command
just-ask bench                # Full head-to-head benchmark vs Skydive & Freefall
just-ask mcp                  # Start built-in MCP JSON-RPC 2.0 server
```
