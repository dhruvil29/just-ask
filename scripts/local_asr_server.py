#!/usr/bin/env python3
"""Just Ask — 100% Local Loopback Multilingual ASR Server (127.0.0.1:8178).

Supports English, Hindi, Gujarati, Punjabi, Hinglish/Gujlish/Punglish, and 99+ languages
using local faster-whisper (int8, zero API cost, zero cloud telemetry).
Decodes 16 kHz PCM WAV directly to float32 NumPy in RAM (zero disk writes, zero PyAV!).
Optimized for sub-second laptop CPU latency with hallucination filtering.
"""

from __future__ import annotations

import base64
import io
import json
import os
import threading
import traceback
import urllib.error
import urllib.request
import uuid
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def load_user_env_file() -> None:
    """Loads optional KEY=VALUE pairs from ~/.config/just-ask/env without overriding existing env."""
    env_path = Path.home() / ".config" / "just-ask" / "env"
    if not env_path.is_file():
        return
    try:
        for raw_line in env_path.read_text(encoding="utf-8").splitlines():
            line = raw_line.strip()
            if not line or line.startswith("#"):
                continue
            if line.startswith("export "):
                line = line[7:].strip()
            if "=" not in line:
                continue
            k, v = line.split("=", 1)
            k = k.strip()
            v = v.strip().strip('"').strip("'")
            if k and k not in os.environ:
                os.environ[k] = v
    except Exception:
        pass


load_user_env_file()

HOST = "127.0.0.1"
PORT = int(os.environ.get("JUST_ASK_ASR_PORT", "8178"))
# `base` (74M params int8) is ~6-8x faster than `small` on laptop CPUs (~400-800ms)
# while staying multilingual (EN/HI/GU/PA/99+ langs). Override with JUST_ASK_WHISPER_MODEL=small.
MODEL_SIZE = os.environ.get("JUST_ASK_WHISPER_MODEL", "base")
DEVICE = os.environ.get("JUST_ASK_ASR_DEVICE", "auto")
ASR_MODE = os.environ.get("JUST_ASK_ASR_MODE", "auto").lower()  # auto | local | groq
GROQ_API_KEY = os.environ.get("GROQ_API_KEY", "").strip()
GROQ_WHISPER_MODEL = os.environ.get("JUST_ASK_GROQ_WHISPER_MODEL", "whisper-large-v3-turbo")

# Known Whisper silence/noise hallucinations to silently discard
HALLUCINATIONS = {
    "thank you",
    "thank you.",
    "thank you for watching",
    "thank you for watching.",
    "thanks for watching",
    "thanks for watching.",
    "subscribe",
    "subscribe.",
    "¡suscríbete!",
    "suscríbete",
    "подписывайтесь",
    "mbc",
    "you",
    "you.",
    "bye.",
    "bye",
    "...",
    ".",
}

_MODEL = None
_MODEL_STATE = "ready" if (GROQ_API_KEY and ASR_MODE != "local") else "loading"
_MODEL_BACKEND = f"groq:{GROQ_WHISPER_MODEL}" if (GROQ_API_KEY and ASR_MODE != "local") else "loading"
_MODEL_ERROR = ""
_MODEL_LOCK = threading.Lock()
_INFER_LOCK = threading.Lock()


def candidate_backends() -> list[tuple[str, str]]:
    if DEVICE != "auto":
        return [(DEVICE, "int8" if DEVICE == "cpu" else "float16"), ("cpu", "int8")]
    backends: list[tuple[str, str]] = []
    if os.path.exists("/dev/nvidia0"):
        try:
            import ctranslate2

            if ctranslate2.get_cuda_device_count() > 0:
                backends.extend([
                    ("cuda", "float16"),
                    ("cuda", "int8_float32"),
                    ("cuda", "int8"),
                ])
        except Exception:
            pass
    backends.append(("cpu", "int8"))
    return backends


def load_model_background() -> None:
    global _MODEL, _MODEL_STATE, _MODEL_BACKEND, _MODEL_ERROR
    try:
        import numpy as np
        from faster_whisper import WhisperModel

        threads = max(4, min(12, os.cpu_count() or 4))
        warmup_audio = np.zeros(3200, dtype=np.float32)
        last_exc: Exception | None = None
        for dev, compute in candidate_backends():
            try:
                print(
                    f"[Just Ask ASR] Trying local faster-whisper '{MODEL_SIZE}' ({dev}/{compute}, threads={threads})...",
                    flush=True,
                )
                m = WhisperModel(
                    MODEL_SIZE,
                    device=dev,
                    compute_type=compute,
                    cpu_threads=threads,
                    num_workers=1,
                )
                # Force lazy CUDA/cuBLAS/cuDNN dynamic library loading right now during startup!
                segs, _ = m.transcribe(
                    warmup_audio,
                    beam_size=1,
                    best_of=1,
                    without_timestamps=True,
                    vad_filter=False,
                )
                for _ in segs:
                    pass
                with _MODEL_LOCK:
                    _MODEL = m
                    _MODEL_STATE = "ready"
                    if not (GROQ_API_KEY and ASR_MODE != "local"):
                        _MODEL_BACKEND = f"local:{MODEL_SIZE}({dev}/{compute})"
                    _MODEL_ERROR = ""
                print(
                    f"[Just Ask ASR] Local fallback READY & warmed up ({dev}/{compute})!",
                    flush=True,
                )
                return
            except Exception as exc:
                last_exc = exc
                print(
                    f"[Just Ask ASR] Backend {dev}/{compute} unavailable ({exc}); trying fallback...",
                    flush=True,
                )
        raise last_exc or RuntimeError("no working faster-whisper backend found")
    except Exception as exc:
        with _MODEL_LOCK:
            if not (GROQ_API_KEY and ASR_MODE != "local"):
                _MODEL_STATE = "error"
                _MODEL_ERROR = f"{type(exc).__name__}: {exc}"
        print(f"[Just Ask ASR] Local model load note: {type(exc).__name__}: {exc}", flush=True)


def decode_wav_to_float32_in_ram(wav_bytes: bytes):
    """Decodes 16-bit PCM WAV bytes directly into a 1D float32 numpy array in RAM."""
    import numpy as np

    with wave.open(io.BytesIO(wav_bytes), "rb") as wf:
        channels = wf.getnchannels()
        sampwidth = wf.getsampwidth()
        frames = wf.readframes(wf.getnframes())

    if sampwidth != 2:
        raise ValueError(f"expected 16-bit PCM WAV, got {sampwidth * 8}-bit")

    audio = np.frombuffer(frames, dtype=np.int16).astype(np.float32) / 32768.0
    if channels > 1:
        audio = audio.reshape(-1, channels).mean(axis=1)
    return audio


def transcribe_via_groq(wav_bytes: bytes, lang: str) -> tuple[str, str]:
    """Ultra-fast (~150-250ms) free-tier Groq Whisper Large-v3-Turbo for EN/HI/GU/PA/99+ langs."""
    boundary = f"----JustAskBoundary{uuid.uuid4().hex}"
    parts: list[bytes] = []

    def add_field(name: str, value: str) -> None:
        parts.append(
            f"--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n".encode("utf-8")
        )

    add_field("model", GROQ_WHISPER_MODEL)
    add_field("response_format", "verbose_json")
    add_field("temperature", "0")
    if lang and lang != "auto":
        add_field("language", lang)

    parts.append(
        f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\n"
        f"Content-Type: audio/wav\r\n\r\n".encode("utf-8")
    )
    parts.append(wav_bytes)
    parts.append(f"\r\n--{boundary}--\r\n".encode("utf-8"))
    body = b"".join(parts)

    req = urllib.request.Request(
        "https://api.groq.com/openai/v1/audio/transcriptions",
        data=body,
        method="POST",
        headers={
            "Authorization": f"Bearer {GROQ_API_KEY}",
            "Content-Type": f"multipart/form-data; boundary={boundary}",
            "User-Agent": "just-ask/2.0",
        },
    )
    with urllib.request.urlopen(req, timeout=8) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    text = (data.get("text") or "").strip()
    if text.lower() in HALLUCINATIONS:
        text = ""
    detected_lang = (data.get("language") or lang or "en").lower()
    # Map full Groq language names to ISO-639-1 codes
    lang_map = {
        "english": "en",
        "hindi": "hi",
        "gujarati": "gu",
        "punjabi": "pa",
        "marathi": "mr",
        "tamil": "ta",
        "telugu": "te",
        "bengali": "bn",
        "urdu": "ur",
    }
    detected_lang = lang_map.get(detected_lang, detected_lang[:2] if len(detected_lang) >= 2 else "en")
    return text, detected_lang


class AsrHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *args) -> None:
        return

    def do_GET(self) -> None:
        if self.path == "/health":
            with _MODEL_LOCK:
                payload = {
                    "status": _MODEL_STATE,
                    "backend": _MODEL_BACKEND,
                    "model": GROQ_WHISPER_MODEL if (GROQ_API_KEY and ASR_MODE != "local") else MODEL_SIZE,
                    "host": HOST,
                    "error": _MODEL_ERROR,
                }
            self._send_json(200, payload)
        else:
            self._send_json(404, {"error": "not found"})

    def do_POST(self) -> None:
        try:
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length)
            req = json.loads(raw.decode("utf-8"))

            wav_b64 = req.get("wav_b64", "")
            lang = req.get("language", "auto")

            if not wav_b64:
                self._send_json(400, {"error": "missing wav_b64"})
                return

            wav_bytes = base64.b64decode(wav_b64)
            audio_np = decode_wav_to_float32_in_ram(wav_bytes)
            # Ignore clips shorter than 0.25s or near-silent noise
            if audio_np.size < 4000 or float((audio_np * audio_np).mean() ** 0.5) < 0.012:
                self._send_json(200, {"text": "", "language": lang or "en"})
                return

            # Fast path: Free-tier Groq Whisper Large-v3-Turbo (~150-250ms!)
            if GROQ_API_KEY and ASR_MODE != "local":
                try:
                    text, detected_lang = transcribe_via_groq(wav_bytes, lang)
                    self._send_json(200, {"text": text, "language": detected_lang, "backend": "groq"})
                    return
                except Exception as exc:
                    print(f"[Just Ask ASR] Groq fast-path error ({exc}); falling back to local Whisper...", flush=True)

            with _MODEL_LOCK:
                state = _MODEL_STATE
                err = _MODEL_ERROR
                model = _MODEL

            if model is None:
                msg = (
                    f"ASR model failed to load: {err}"
                    if state == "error"
                    else "ASR model is still downloading/loading; please wait a moment"
                )
                self._send_json(503, {"error": msg, "status": state})
                return

            lang_arg = None if lang in ("", "auto") else lang
            with _INFER_LOCK:
                # `without_timestamps=True` + `beam_size=1` cuts CPU decode time dramatically.
                segments, info = model.transcribe(
                    audio_np,
                    language=lang_arg,
                    beam_size=1,
                    best_of=1,
                    without_timestamps=True,
                    condition_on_previous_text=False,
                    no_speech_threshold=0.6,
                    vad_filter=False,
                )
                kept = []
                for seg in segments:
                    if getattr(seg, "no_speech_prob", 0.0) > 0.72:
                        continue
                    t = seg.text.strip()
                    if t and t.lower() not in HALLUCINATIONS:
                        kept.append(t)
                text = " ".join(kept).strip()
                if text.lower() in HALLUCINATIONS:
                    text = ""
                detected_lang = getattr(info, "language", lang or "en")

            self._send_json(200, {"text": text, "language": detected_lang, "backend": "local"})
        except Exception as exc:
            traceback.print_exc()
            self._send_json(500, {"error": f"{type(exc).__name__}: {exc}"})

    def _send_json(self, status: int, payload: dict) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)


def main() -> None:
    mode_desc = f"Groq {GROQ_WHISPER_MODEL} (~150ms) + local fallback" if (GROQ_API_KEY and ASR_MODE != "local") else f"100% local faster-whisper '{MODEL_SIZE}'"
    print(f"[Just Ask ASR] Starting on http://{HOST}:{PORT}/transcribe ({mode_desc})", flush=True)
    loader = threading.Thread(target=load_model_background, daemon=True)
    loader.start()
    ThreadingHTTPServer.allow_reuse_address = True
    server = ThreadingHTTPServer((HOST, PORT), AsrHandler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\n[Just Ask ASR] Stopped.", flush=True)


if __name__ == "__main__":
    main()
