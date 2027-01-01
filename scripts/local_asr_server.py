#!/usr/bin/env python3
"""Just Ask — 100% Local Loopback Multilingual ASR Server (127.0.0.1:8178).

Supports English, Hindi, Gujarati, Punjabi, Hinglish/Gujlish/Punglish, and 99+ languages
using local faster-whisper (int8, zero API cost, zero cloud telemetry).
Binds STRICTLY to 127.0.0.1 so microphone audio NEVER leaves your Linux laptop.
"""

from __future__ import annotations

import base64
import json
import os
import tempfile
from http.server import BaseHTTPRequestHandler, HTTPServer

HOST = "127.0.0.1"
PORT = int(os.environ.get("JUST_ASK_ASR_PORT", "8178"))
MODEL_SIZE = os.environ.get("JUST_ASK_WHISPER_MODEL", "small")
DEVICE = os.environ.get("JUST_ASK_ASR_DEVICE", "auto")

_MODEL = None


def get_model():
    global _MODEL
    if _MODEL is None:
        from faster_whisper import WhisperModel

        compute = "int8" if DEVICE in ("auto", "cpu") else "float16"
        print(f"[Just Ask ASR] Loading faster-whisper '{MODEL_SIZE}' ({compute}) locally...")
        _MODEL = WhisperModel(MODEL_SIZE, device="cpu" if DEVICE == "auto" else DEVICE, compute_type=compute)
        print("[Just Ask ASR] Model ready on 127.0.0.1!")
    return _MODEL


class AsrHandler(BaseHTTPRequestHandler):
    def log_message(self, format: str, *args) -> None:
        return

    def do_GET(self) -> None:
        if self.path == "/health":
            body = json.dumps({"status": "ok", "model": MODEL_SIZE, "host": HOST}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.end_headers()

    def do_POST(self) -> None:
        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length)
        try:
            req = json.loads(raw.decode("utf-8"))
        except Exception as exc:
            self._send_json(400, {"error": f"bad json: {exc}"})
            return

        wav_b64 = req.get("wav_b64", "")
        lang = req.get("language", "auto")
        hotwords = req.get("hotwords", "")

        if not wav_b64:
            self._send_json(400, {"error": "missing wav_b64"})
            return

        wav_bytes = base64.b64decode(wav_b64)
        with tempfile.NamedTemporaryFile(suffix=".wav", delete=True) as tmp:
            tmp.write(wav_bytes)
            tmp.flush()
            model = get_model()
            lang_arg = None if lang in ("", "auto") else lang
            segments, info = model.transcribe(
                tmp.name,
                language=lang_arg,
                beam_size=1,
                vad_filter=False,
                initial_prompt=hotwords or None,
            )
            text = " ".join(seg.text.strip() for seg in segments).strip()
            detected_lang = getattr(info, "language", lang or "en")

        self._send_json(200, {"text": text, "language": detected_lang})

    def _send_json(self, status: int, payload: dict) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main() -> None:
    print(f"[Just Ask ASR] Listening strictly on http://{HOST}:{PORT}/transcribe")
    server = HTTPServer((HOST, PORT), AsrHandler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\n[Just Ask ASR] Stopped.")


if __name__ == "__main__":
    main()
