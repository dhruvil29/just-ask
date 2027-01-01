//! Zero-dependency RFC 2083 PNG encoder + Base64 helper for sending real PrivacyShield-masked
//! screenshots (`data:image/png;base64,...`) to Multimodal Vision LLMs (Ollama, Gemini, OpenRouter, OpenAI).
//! Downscales frames cleanly to target width (default 640px) for minimal token & upload latency.

use crate::frame::FrameBuffer;

/// Encodes `FrameBuffer` (RGB24) into a valid PNG byte stream, downscaling to `max_width` if wider.
pub fn encode_frame_png(frame: &FrameBuffer, max_width: u32) -> Vec<u8> {
    let (w, h, rgb) = if frame.width > max_width && max_width > 0 {
        downscale_rgb(frame, max_width)
    } else {
        (frame.width, frame.height, frame.rgb.clone())
    };
    encode_rgb_png(w, h, &rgb)
}

/// Encodes `FrameBuffer` directly to a `data:image/png;base64,...` data URI.
pub fn frame_to_data_uri(frame: &FrameBuffer, max_width: u32) -> String {
    let png = encode_frame_png(frame, max_width);
    format!("data:image/png;base64,{}", base64_encode(&png))
}

fn downscale_rgb(frame: &FrameBuffer, max_width: u32) -> (u32, u32, Vec<u8>) {
    let new_w = max_width.max(1);
    let new_h = ((frame.height as u64 * new_w as u64) / frame.width.max(1) as u64).max(1) as u32;
    let mut out = vec![0u8; (new_w as usize) * (new_h as usize) * 3];
    for y in 0..new_h {
        let src_y = ((y as u64 * frame.height as u64) / new_h as u64).min(frame.height as u64 - 1) as usize;
        for x in 0..new_w {
            let src_x = ((x as u64 * frame.width as u64) / new_w as u64).min(frame.width as u64 - 1) as usize;
            let si = (src_y * frame.width as usize + src_x) * 3;
            let di = (y as usize * new_w as usize + x as usize) * 3;
            if si + 2 < frame.rgb.len() {
                out[di] = frame.rgb[si];
                out[di + 1] = frame.rgb[si + 1];
                out[di + 2] = frame.rgb[si + 2];
            }
        }
    }
    (new_w, new_h, out)
}

pub fn encode_rgb_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() + 128);
    // PNG signature
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    // IHDR chunk
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // color type: Truecolor RGB
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_chunk(&mut out, b"IHDR", &ihdr);

    // Raw filtered scanlines (filter type 0 = None per row)
    let row_bytes = (width as usize) * 3;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0);
        let start = y * row_bytes;
        let end = (start + row_bytes).min(rgb.len());
        if start < end {
            raw.extend_from_slice(&rgb[start..end]);
        }
        let written = end.saturating_sub(start);
        if written < row_bytes {
            raw.resize(raw.len() + (row_bytes - written), 0);
        }
    }

    // Compress scanlines using fast pure-Rust RFC 1951 Fixed-Huffman DEFLATE (dist=1 & dist=3 RGB runs)
    let zlib = zlib_compress_fast(&raw);
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

struct BitWriter {
    buf: Vec<u8>,
    acc: u32,
    bits: u32,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            acc: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_lsb(&mut self, val: u32, n: u32) {
        self.acc |= val << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.buf.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    #[inline]
    fn write_huff_msb(&mut self, code: u32, n: u32) {
        // RFC 1951 Huffman codes are packed MSB-first into the LSB-first bitstream
        let mut rev = 0u32;
        for i in 0..n {
            if (code >> (n - 1 - i)) & 1 != 0 {
                rev |= 1 << i;
            }
        }
        self.write_lsb(rev, n);
    }

    #[inline]
    fn emit_lit_len(&mut self, sym: u32) {
        if sym <= 143 {
            self.write_huff_msb(0x30 + sym, 8);
        } else if sym <= 255 {
            self.write_huff_msb(0x190 + (sym - 144), 9);
        } else if sym <= 279 {
            self.write_huff_msb(sym - 256, 7);
        } else {
            self.write_huff_msb(0xC0 + (sym - 280), 8);
        }
    }

    #[inline]
    fn emit_match(&mut self, length: usize, dist_code: u32) {
        // RFC 1951 Section 3.2.5 length codes (3..=258)
        const LEN_BASE: [u16; 29] = [
            3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
            115, 131, 163, 195, 227, 258,
        ];
        const LEN_EXTRA: [u8; 29] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
        ];
        let len = length as u16;
        let idx = if len == 258 {
            28
        } else {
            let mut k = 0usize;
            while k + 1 < 28 && LEN_BASE[k + 1] <= len {
                k += 1;
            }
            k
        };
        self.emit_lit_len(257 + idx as u32);
        let extra = LEN_EXTRA[idx] as u32;
        if extra > 0 {
            self.write_lsb((len - LEN_BASE[idx]) as u32, extra);
        }
        // Fixed distance code (5 bits MSB-first; dist=1 -> code 0, dist=3 -> code 2, 0 extra bits)
        self.write_huff_msb(dist_code, 5);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.buf.push((self.acc & 0xFF) as u8);
        }
        self.buf
    }
}

/// Fast zero-dependency RFC 1950 + RFC 1951 zlib compressor optimized for RGB24 UI screenshots.
/// Compresses repeated bytes (dist=1) and repeated RGB24 pixels (dist=3) via Fixed Huffman codes.
fn zlib_compress_fast(data: &[u8]) -> Vec<u8> {
    let mut bw = BitWriter::new(data.len() / 4 + 64);
    bw.buf.push(0x78); // CMF: deflate, 32K window
    bw.buf.push(0x01); // FLG: fastest compression, valid FCHECK

    // BFINAL=1 (1 bit), BTYPE=01 (Fixed Huffman, 2 bits -> LSB first: 0b01 = 1)
    bw.write_lsb(1, 1);
    bw.write_lsb(1, 2);

    let n = data.len();
    let mut i = 0usize;
    while i < n {
        // Check dist=1 match (repeated byte) and dist=3 match (repeated RGB pixel)
        let mut best_len = 0usize;
        let mut best_dist_code = 0u32;

        if i >= 1 && i + 2 < n && data[i] == data[i - 1] && data[i + 1] == data[i - 1] && data[i + 2] == data[i - 1] {
            let max_l = (n - i).min(258);
            let mut l = 3usize;
            let b = data[i - 1];
            while l < max_l && data[i + l] == b {
                l += 1;
            }
            best_len = l;
            best_dist_code = 0; // distance 1
        }
        if best_len < 258 && i >= 3 && i + 2 < n && data[i] == data[i - 3] && data[i + 1] == data[i - 2] && data[i + 2] == data[i - 1] {
            let max_l = (n - i).min(258);
            let mut l = 3usize;
            while l < max_l && data[i + l] == data[i + l - 3] {
                l += 1;
            }
            if l > best_len {
                best_len = l;
                best_dist_code = 2; // distance 3
            }
        }

        if best_len >= 3 {
            bw.emit_match(best_len, best_dist_code);
            i += best_len;
        } else {
            bw.emit_lit_len(data[i] as u32);
            i += 1;
        }
    }

    // End of block (symbol 256)
    bw.emit_lit_len(256);
    let mut out = bw.finish();
    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = crc32_update(0xFFFF_FFFF, chunk_type);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

pub fn base64_encode(input: &[u8]) -> String {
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
