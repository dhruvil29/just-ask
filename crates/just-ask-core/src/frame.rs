//! Zero-copy-friendly FrameBuffer, 16x16 perceptual TileDiffer with animated-banner
//! suppression, temporal RingBuffer, and full-duplex System Audio Cue tracking.

use std::collections::VecDeque;

use crate::ui_graph::Rect;

pub const TILE_GRID: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    pub width: u32,
    pub height: u32,
    /// RGB24 pixel payload (3 bytes per pixel).
    pub rgb: Vec<u8>,
    pub timestamp_ms: u64,
    pub sequence: u64,
    pub redacted_rects: Vec<Rect>,
}

impl FrameBuffer {
    pub fn blank(width: u32, height: u32, timestamp_ms: u64, sequence: u64) -> Self {
        Self {
            width,
            height,
            rgb: vec![0u8; (width as usize) * (height as usize) * 3],
            timestamp_ms,
            sequence,
            redacted_rects: Vec::new(),
        }
    }

    /// Paint a solid black rectangle directly in-place (used by PrivacyShield before any encoding).
    pub fn blackout_rect(&mut self, rect: Rect) {
        let x0 = rect.x.max(0) as u32;
        let y0 = rect.y.max(0) as u32;
        let x1 = (rect.x + rect.w).max(0).min(self.width as i32) as u32;
        let y1 = (rect.y + rect.h).max(0).min(self.height as i32) as u32;
        for y in y0..y1 {
            let row_start = ((y * self.width + x0) * 3) as usize;
            let row_end = ((y * self.width + x1) * 3) as usize;
            if row_end <= self.rgb.len() {
                self.rgb[row_start..row_end].fill(0);
            }
        }
        self.redacted_rects.push(rect);
    }

    /// Paint a colored solid rectangle (used by SimDesktop and test fixtures).
    pub fn fill_rect(&mut self, rect: Rect, color: [u8; 3]) {
        let x0 = rect.x.max(0) as u32;
        let y0 = rect.y.max(0) as u32;
        let x1 = (rect.x + rect.w).max(0).min(self.width as i32) as u32;
        let y1 = (rect.y + rect.h).max(0).min(self.height as i32) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = ((y * self.width + x) * 3) as usize;
                if idx + 2 < self.rgb.len() {
                    self.rgb[idx] = color[0];
                    self.rgb[idx + 1] = color[1];
                    self.rgb[idx + 2] = color[2];
                }
            }
        }
    }

    /// Compute 16x16 grid FNV-1a tile hashes in < 1 ms.
    pub fn tile_hashes(&self) -> [u64; TILE_GRID * TILE_GRID] {
        let mut hashes = [0xcbf29ce484222325u64; TILE_GRID * TILE_GRID];
        if self.width == 0 || self.height == 0 || self.rgb.is_empty() {
            return hashes;
        }
        let step_x = (self.width as usize / TILE_GRID).max(1);
        let step_y = (self.height as usize / TILE_GRID).max(1);

        for ty in 0..TILE_GRID {
            let py = (ty * step_y).min(self.height as usize - 1);
            for tx in 0..TILE_GRID {
                let px = (tx * step_x).min(self.width as usize - 1);
                let mut h = 0xcbf29ce484222325u64;
                // Sample 4 points inside each tile for speed + accuracy
                for dy in [0, step_y / 2] {
                    let sy = (py + dy).min(self.height as usize - 1);
                    for dx in [0, step_x / 2] {
                        let sx = (px + dx).min(self.width as usize - 1);
                        let idx = (sy * self.width as usize + sx) * 3;
                        if idx + 2 < self.rgb.len() {
                            for c in 0..3 {
                                h ^= self.rgb[idx + c] as u64;
                                h = h.wrapping_mul(0x100000001b3);
                            }
                        }
                    }
                }
                hashes[ty * TILE_GRID + tx] = h;
            }
        }
        hashes
    }

    pub fn is_all_black(&self) -> bool {
        self.rgb.iter().all(|&b| b == 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameGateDecision {
    /// Meaningful new screen content or UI change; forward to model.
    Forward { changed_tiles: usize, ui_changed: bool },
    /// Identical frame; skip.
    DropUnchanged,
    /// Only previously noisy/animated tiles changed while UI graph remained identical.
    DropAnimatedBanner { noisy_tiles: usize },
    /// Blank/corrupted capture frame (e.g., Linux X11 Chromium race #3717); reject.
    DropBlankFrame,
}

/// 16x16 perceptual TileDiffer with animated-banner / video ticker suppression.
pub struct TileDiffer {
    prev_hashes: Option<[u64; TILE_GRID * TILE_GRID]>,
    prev_ui_fp: Option<u64>,
    tile_churn: [u16; TILE_GRID * TILE_GRID],
}

impl Default for TileDiffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TileDiffer {
    pub fn new() -> Self {
        Self {
            prev_hashes: None,
            prev_ui_fp: None,
            tile_churn: [0; TILE_GRID * TILE_GRID],
        }
    }

    pub fn evaluate(&mut self, frame: &FrameBuffer, ui_fingerprint: u64, allow_blank: bool) -> FrameGateDecision {
        if !allow_blank && frame.is_all_black() && frame.redacted_rects.is_empty() {
            return FrameGateDecision::DropBlankFrame;
        }

        let hashes = frame.tile_hashes();
        let ui_changed = self.prev_ui_fp != Some(ui_fingerprint);

        let Some(prev) = self.prev_hashes else {
            self.prev_hashes = Some(hashes);
            self.prev_ui_fp = Some(ui_fingerprint);
            return FrameGateDecision::Forward {
                changed_tiles: TILE_GRID * TILE_GRID,
                ui_changed: true,
            };
        };

        let mut changed_tiles = 0usize;
        let mut non_noisy_changed = 0usize;
        let mut noisy_changed = 0usize;

        for i in 0..(TILE_GRID * TILE_GRID) {
            if hashes[i] != prev[i] {
                changed_tiles += 1;
                self.tile_churn[i] = self.tile_churn[i].saturating_add(1);
                if self.tile_churn[i] >= 3 {
                    noisy_changed += 1;
                } else {
                    non_noisy_changed += 1;
                }
            } else {
                self.tile_churn[i] = self.tile_churn[i].saturating_sub(1);
            }
        }

        self.prev_hashes = Some(hashes);
        self.prev_ui_fp = Some(ui_fingerprint);

        if changed_tiles == 0 && !ui_changed {
            return FrameGateDecision::DropUnchanged;
        }

        if !ui_changed && non_noisy_changed == 0 && noisy_changed > 0 {
            return FrameGateDecision::DropAnimatedBanner {
                noisy_tiles: noisy_changed,
            };
        }

        FrameGateDecision::Forward {
            changed_tiles,
            ui_changed,
        }
    }
}

/// Real-time system audio cue captured alongside video for full-duplex A/V perception.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioCue {
    pub timestamp_ms: u64,
    pub source: String,
    pub transcript_or_label: String,
    pub rms_db: f32,
}

/// Bounded temporal ring buffer holding recent frames and system-audio cues.
pub struct TemporalRingBuffer {
    max_frames: usize,
    frames: VecDeque<FrameBuffer>,
    audio_cues: VecDeque<AudioCue>,
}

impl TemporalRingBuffer {
    pub fn new(max_frames: usize) -> Self {
        Self {
            max_frames: max_frames.max(2),
            frames: VecDeque::with_capacity(max_frames),
            audio_cues: VecDeque::with_capacity(32),
        }
    }

    pub fn push_frame(&mut self, frame: FrameBuffer) {
        if self.frames.len() >= self.max_frames {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    pub fn push_audio_cue(&mut self, cue: AudioCue) {
        if self.audio_cues.len() >= 32 {
            self.audio_cues.pop_front();
        }
        self.audio_cues.push_back(cue);
    }

    pub fn latest_frame(&self) -> Option<&FrameBuffer> {
        self.frames.back()
    }

    pub fn recent_audio_cues(&self, since_ms: u64) -> Vec<&AudioCue> {
        self.audio_cues
            .iter()
            .filter(|c| c.timestamp_ms >= since_ms)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}
