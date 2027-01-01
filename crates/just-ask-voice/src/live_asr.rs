//! Live Audio WAV PCM Reader/Writer + Local Loopback Streaming ASR Bridge (Subsystem B4).
//! Connects to local `whisper-server` / `sherpa-onnx` / `IndicConformer` HTTP endpoints
//! strictly on `127.0.0.1` (zero audio ever leaves the user's computer in local mode!),
//! streams 20ms frames through `FastEndpointDetector`, and supports contextual hotword boosting.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use just_ask_core::json::JsonValue;

use crate::endpoint::{EndpointConfig, EndpointState, FastEndpointDetector};
use crate::languages::{AsrEngine, select_asr_engine};

#[derive(Debug, Clone)]
pub struct WavAudio {
    pub sample_rate: u32,
    pub channels: u16,
    /// Normalized mono PCM samples in [-1.0, 1.0].
    pub samples: Vec<f32>,
}

/// Decodes a standard 16-bit PCM WAV file into normalized mono float samples (zero dependencies).
pub fn read_wav_file(path: impl AsRef<Path>) -> Result<WavAudio, String> {
    let bytes = fs::read(path.as_ref()).map_err(|e| format!("failed to read wav: {e}"))?;
    parse_wav_bytes(&bytes)
}

pub fn parse_wav_bytes(bytes: &[u8]) -> Result<WavAudio, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid RIFF/WAVE header".into());
    }

    let mut pos = 12usize;
    let mut sample_rate = 16_000u32;
    let mut channels = 1u16;
    let mut bits_per_sample = 16u16;
    let mut pcm_data: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        pos += 8;
        if pos + size > bytes.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            channels = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]);
            sample_rate = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]);
            bits_per_sample = u16::from_le_bytes([bytes[pos + 14], bytes[pos + 15]]);
        } else if id == b"data" {
            pcm_data = Some(&bytes[pos..pos + size]);
        }
        pos += size + (size % 2);
    }

    let data = pcm_data.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if bits_per_sample != 16 {
        return Err(format!("unsupported WAV bit depth {bits_per_sample} (expected 16-bit PCM)"));
    }

    let ch = channels.max(1) as usize;
    let mut samples = Vec::with_capacity(data.len() / (2 * ch));
    for frame in data.chunks_exact(2 * ch) {
        let mut sum = 0.0f32;
        for c in 0..ch {
            let s = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]);
            sum += s as f32 / 32768.0;
        }
        samples.push(sum / ch as f32);
    }

    Ok(WavAudio {
        sample_rate,
        channels,
        samples,
    })
}

/// Encodes mono f32 samples into a standard 16 kHz 16-bit PCM WAV byte buffer.
pub fn encode_wav_16k_mono(samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&16_000u32.to_le_bytes()); // sample rate
    out.extend_from_slice(&(16_000u32 * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&clamped.to_le_bytes());
    }
    out
}

#[derive(Debug, Clone)]
pub struct TranscriptionResult {
    pub text: String,
    pub language: String,
    pub engine: AsrEngine,
    pub endpoint_ms: u64,
    pub asr_latency_ms: u64,
}

/// Privacy-locked local ASR client (loopback `127.0.0.1` / `localhost` ONLY!).
/// Works with local `sherpa-onnx` / `IndicConformer` / `whisper-server` HTTP servers.
pub struct LocalAsrClient {
    pub endpoint_url: String,
    pub language_hint: String,
    pub code_switching: bool,
    pub hotwords: Vec<String>,
}

impl LocalAsrClient {
    pub fn new(endpoint_url: impl Into<String>, language_hint: impl Into<String>) -> Result<Self, String> {
        let url = endpoint_url.into();
        if !is_loopback(&url) {
            return Err(format!(
                "LocalAsrClient security guard refused non-loopback host: '{url}' (voice stays on this device!)"
            ));
        }
        Ok(Self {
            endpoint_url: url,
            language_hint: language_hint.into(),
            code_switching: true,
            hotwords: vec![
                "Just Ask".into(),
                "Chrome".into(),
                "Search".into(),
                "Dark Mode".into(),
                "WhatsApp".into(),
                "Apply".into(),
            ],
        })
    }

    /// Runs streaming 20ms endpointing over PCM audio, then posts the trimmed speech segment
    /// to the local loopback ASR server (`127.0.0.1`) with language & hotword hints.
    pub fn transcribe_stream(&self, wav: &WavAudio) -> Result<TranscriptionResult, String> {
        let frame_len = ((wav.sample_rate as usize) * 20 / 1000).max(1);
        let mut detector = FastEndpointDetector::new(EndpointConfig::default());
        let mut endpoint_ms = 0u64;
        let mut speech_end_idx = wav.samples.len();

        for (i, chunk) in wav.samples.chunks(frame_len).enumerate() {
            if let EndpointState::Endpointed { endpoint_latency_ms, .. } = detector.push_frame(chunk, false) {
                endpoint_ms = endpoint_latency_ms;
                speech_end_idx = ((i + 1) * frame_len).min(wav.samples.len());
                break;
            }
        }

        let trimmed = &wav.samples[..speech_end_idx];
        let wav_bytes = encode_wav_16k_mono(trimmed);
        let wav_b64 = base64_encode(&wav_bytes);
        let engine = select_asr_engine(&self.language_hint, self.code_switching);

        let mut payload = JsonValue::object();
        payload.insert("language", self.language_hint.as_str());
        payload.insert("engine", format!("{engine:?}"));
        payload.insert("sample_rate", wav.sample_rate as u64);
        payload.insert("sample_count", trimmed.len() as u64);
        payload.insert("hotwords", self.hotwords.join(","));
        payload.insert("wav_b64", wav_b64);
        let body = payload.to_json_string();

        let t0 = Instant::now();
        let (status, resp_body) = post_loopback_json(&self.endpoint_url, &body)?;
        let asr_latency_ms = t0.elapsed().as_millis() as u64;

        let parsed = JsonValue::parse(&resp_body)
            .map_err(|e| format!("invalid local ASR JSON (HTTP {status}): {e} | body='{resp_body}'"))?;
        if status >= 400 {
            let err_msg = parsed
                .get("error")
                .and_then(JsonValue::as_str)
                .unwrap_or(&resp_body);
            return Err(format!("ASR HTTP {status}: {err_msg}"));
        }
        let text = parsed
            .get("text")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let language = parsed
            .get("language")
            .and_then(JsonValue::as_str)
            .unwrap_or(&self.language_hint)
            .to_string();

        Ok(TranscriptionResult {
            text,
            language,
            engine,
            endpoint_ms,
            asr_latency_ms,
        })
    }

    /// Queries `GET /health` on the local loopback ASR server (`ready`, `loading`, or `error`).
    pub fn check_health(&self) -> Result<String, String> {
        let rest = self.endpoint_url.strip_prefix("http://").ok_or("expected http://")?;
        let host_port = rest.split('/').next().unwrap_or("127.0.0.1:8178");
        let mut stream = TcpStream::connect(host_port)
            .map_err(|e| format!("ASR server not reachable on {host_port}: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let req = format!("GET /health HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut raw = String::new();
        stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;
        let (_, body) = raw
            .split_once("\r\n\r\n")
            .or_else(|| raw.split_once("\n\n"))
            .ok_or("empty /health response")?;
        let parsed = JsonValue::parse(body).map_err(|e| format!("bad /health JSON: {e}"))?;
        let status = parsed
            .get("status")
            .and_then(JsonValue::as_str)
            .unwrap_or("ok")
            .to_string();
        if status == "error" {
            let err = parsed.get("error").and_then(JsonValue::as_str).unwrap_or("unknown");
            return Err(format!("ASR server error: {err}"));
        }
        Ok(status)
    }
}

fn is_loopback(url: &str) -> bool {
    let rest = url.strip_prefix("http://").unwrap_or("");
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn post_loopback_json(url: &str, body: &str) -> Result<(u16, String), String> {
    let rest = url.strip_prefix("http://").ok_or("expected http:// loopback URL")?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/transcribe"),
    };
    let mut stream = TcpStream::connect(host_port)
        .map_err(|e| format!("local ASR server unreachable at {host_port}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| format!("ASR read timeout/error: {e}"))?;
    let (head, resp_body) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .ok_or_else(|| format!("empty/truncated ASR HTTP response (len={})", raw.len()))?;
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(200);
    Ok((status, resp_body.to_string()))
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}
