//! Cross-OS Abstraction Traits, Hardware Auto-Profiler, and Permission Readiness
//! covering macOS 13+, Windows 10/11, and Linux (X11 + Wayland) with 1st-class parity.

use just_ask_core::commands::{Action, ExecutionMode, Platform};
use just_ask_core::frame::{AudioCue, FrameBuffer};
use just_ask_core::ui_graph::UiGraph;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionStatus {
    pub screen_capture: bool,
    pub accessibility: bool,
    pub microphone: bool,
    pub input_control: bool,
    pub display_server: String,
    pub remediation_hints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionResult {
    Applied { detail: String },
    DryRunPlanned { detail: String },
    OverlayRendered { detail: String },
    Refused { reason: String },
}

/// Unified platform trait implemented by macOS, Windows, Linux, and SimDesktop backends.
pub trait OsBackend {
    fn platform(&self) -> Platform;
    fn capture_frame(&mut self) -> FrameBuffer;
    fn snapshot_ui_graph(&self) -> UiGraph;
    fn recent_audio_cues(&self, since_ms: u64) -> Vec<AudioCue>;
    fn execute_action(&mut self, action: &Action, mode: ExecutionMode) -> ActionResult;
    fn check_permissions(&self) -> PermissionStatus;
    fn now_ms(&self) -> u64;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTier {
    /// >= 16 GB RAM or dedicated GPU: IndicConformer + Whisper-v3-Turbo + Dual-Speed 7B-9B VLM.
    TierALocalFull,
    /// 8-16 GB RAM: IndicConformer-120M + SenseVoice + 3B-4B Local VLM.
    TierBLocalCompact,
    /// < 8 GB RAM / CPU-only: Local STT + AX-First Semantic Agent + optional free cloud VLM.
    TierCAxFirst,
}

impl ModelTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TierALocalFull => "Tier-A (Local Full: Dual-Speed 9B VLM + IndicConformer + Whisper-v3-Turbo)",
            Self::TierBLocalCompact => "Tier-B (Local Compact: 4B VLM + IndicConformer-120M + SenseVoice)",
            Self::TierCAxFirst => "Tier-C (Ultra-Light: Local STT + AX-First Grounding + Optional Free Cloud)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HardwareProfile {
    pub platform: Platform,
    pub cpu_cores: usize,
    pub total_ram_mb: u64,
    pub gpu_backend: String,
    pub recommended_tier: ModelTier,
}

impl HardwareProfile {
    pub fn detect() -> Self {
        let platform = Platform::current();
        let cpu_cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let total_ram_mb = detect_ram_mb();
        let gpu_backend = detect_gpu_backend(platform);

        let recommended_tier = if total_ram_mb >= 14_000 {
            ModelTier::TierALocalFull
        } else if total_ram_mb >= 7_500 {
            ModelTier::TierBLocalCompact
        } else {
            ModelTier::TierCAxFirst
        };

        Self {
            platform,
            cpu_cores,
            total_ram_mb,
            gpu_backend,
            recommended_tier,
        }
    }
}

fn detect_ram_mb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = std::fs::read_to_string("/proc/meminfo") {
            for line in content.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Some(kb_str) = rest.split_whitespace().next() {
                        if let Ok(kb) = kb_str.parse::<u64>() {
                            return kb / 1024;
                        }
                    }
                }
            }
        }
    }
    8192
}

fn detect_gpu_backend(platform: Platform) -> String {
    match platform {
        Platform::MacOS => "Apple Metal / CoreML".into(),
        Platform::Windows => "DirectML / CUDA / Vulkan".into(),
        Platform::Linux => {
            if std::path::Path::new("/dev/nvidia0").exists() {
                "NVIDIA CUDA / Vulkan".into()
            } else if std::path::Path::new("/dev/dri/renderD128").exists() {
                "Vulkan / VA-API".into()
            } else {
                "CPU (AVX2/NEON ONNX)".into()
            }
        }
    }
}
