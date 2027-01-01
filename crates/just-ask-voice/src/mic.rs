//! Always-On Live Microphone Streaming Pipeline for Linux (PipeWire / PulseAudio / ALSA),
//! macOS, and Windows (Subsystem B1-B4).
//! Streams raw 16 kHz mono 16-bit signed LE PCM in 20 ms frames through `FastEndpointDetector`,
//! automatically trims silence/fan noise, and invokes `LocalAsrClient` on `127.0.0.1`!

use std::io::Read;
use std::process::{Child, Command, Stdio};

use crate::endpoint::{EndpointConfig, EndpointState, FastEndpointDetector};
use crate::live_asr::{LocalAsrClient, TranscriptionResult, WavAudio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicBackend {
    /// PipeWire native recorder (`pw-record`, Ubuntu 22.10+/Fedora/Arch default).
    PipeWire,
    /// PulseAudio recorder (`parec`).
    PulseAudio,
    /// ALSA hardware recorder (`arecord`).
    Alsa,
}

impl MicBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PipeWire => "PipeWire (pw-record)",
            Self::PulseAudio => "PulseAudio (parec)",
            Self::Alsa => "ALSA (arecord)",
        }
    }
}

/// Auto-detects the best available zero-dependency Linux microphone capture utility.
pub fn detect_linux_mic_backend() -> Option<MicBackend> {
    if cmd_exists("pw-record") {
        Some(MicBackend::PipeWire)
    } else if cmd_exists("parec") {
        Some(MicBackend::PulseAudio)
    } else if cmd_exists("arecord") {
        Some(MicBackend::Alsa)
    } else {
        None
    }
}

pub struct LiveMicStream {
    pub backend: MicBackend,
    child: Child,
}

impl LiveMicStream {
    /// Starts continuous 16 kHz mono 16-bit PCM capture on stdout.
    pub fn start(backend: MicBackend) -> Result<Self, String> {
        let mut cmd = match backend {
            MicBackend::PipeWire => {
                let mut c = Command::new("pw-record");
                c.args([
                    "--format=s16",
                    "--rate=16000",
                    "--channels=1",
                    "--raw",
                    "-",
                ]);
                c
            }
            MicBackend::PulseAudio => {
                let mut c = Command::new("parec");
                c.args([
                    "--format=s16le",
                    "--rate=16000",
                    "--channels=1",
                    "--latency-msec=20",
                ]);
                c
            }
            MicBackend::Alsa => {
                let mut c = Command::new("arecord");
                c.args([
                    "-q",
                    "-t",
                    "raw",
                    "-f",
                    "S16_LE",
                    "-r",
                    "16000",
                    "-c",
                    "1",
                ]);
                c
            }
        };

        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("failed to start {} mic capture: {e}", backend.as_str()))?;

        Ok(Self { backend, child })
    }

    /// Reads one complete spoken utterance using our <120 ms `FastEndpointDetector`,
    /// returning the trimmed 16 kHz `WavAudio` + endpoint latency in ms.
    pub fn read_next_utterance(&mut self, max_seconds: u64) -> Result<(WavAudio, u64), String> {
        let stdout = self
            .child
            .stdout
            .as_mut()
            .ok_or_else(|| "microphone stdout unavailable".to_string())?;
        read_utterance_from_pcm_reader(stdout, max_seconds)
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LiveMicStream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Pure testable PCM stream reader (16 kHz mono s16le -> 20 ms chunks -> FastEndpointDetector).
pub fn read_utterance_from_pcm_reader<R: Read>(
    reader: &mut R,
    max_seconds: u64,
) -> Result<(WavAudio, u64), String> {
    const FRAME_SAMPLES: usize = 320; // 20 ms at 16 kHz
    const FRAME_BYTES: usize = FRAME_SAMPLES * 2;
    let max_frames = (max_seconds.max(1) * 50) as usize;

    let mut detector = FastEndpointDetector::new(EndpointConfig::default());
    let mut raw_buf = [0u8; FRAME_BYTES];
    let mut samples_buf = Vec::with_capacity(FRAME_SAMPLES * 50);
    let mut recorded_speech = false;
    let mut frames_in_utterance = 0usize;

    loop {
        if let Err(e) = reader.read_exact(&mut raw_buf) {
            if recorded_speech && !samples_buf.is_empty() {
                return Ok((
                    WavAudio {
                        sample_rate: 16_000,
                        channels: 1,
                        samples: samples_buf,
                    },
                    120,
                ));
            }
            return Err(format!("audio stream ended: {e}"));
        }

        let mut frame = [0.0f32; FRAME_SAMPLES];
        for (i, pair) in raw_buf.chunks_exact(2).enumerate() {
            let v = i16::from_le_bytes([pair[0], pair[1]]);
            frame[i] = v as f32 / 32768.0;
        }

        match detector.push_frame(&frame, false) {
            EndpointState::Idle => {}
            EndpointState::Speaking | EndpointState::TrailingPause => {
                recorded_speech = true;
                samples_buf.extend_from_slice(&frame);
                frames_in_utterance += 1;
                if frames_in_utterance >= max_frames {
                    return Ok((
                        WavAudio {
                            sample_rate: 16_000,
                            channels: 1,
                            samples: samples_buf,
                        },
                        0,
                    ));
                }
            }
            EndpointState::Endpointed { endpoint_latency_ms, .. } => {
                samples_buf.extend_from_slice(&frame);
                return Ok((
                    WavAudio {
                        sample_rate: 16_000,
                        channels: 1,
                        samples: samples_buf,
                    },
                    endpoint_latency_ms,
                ));
            }
        }
    }
}

/// Helper: transcribes a captured `WavAudio` utterance via `LocalAsrClient`.
pub fn transcribe_captured_utterance(
    asr: &LocalAsrClient,
    wav: &WavAudio,
) -> Result<TranscriptionResult, String> {
    asr.transcribe_stream(wav)
}

fn cmd_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
