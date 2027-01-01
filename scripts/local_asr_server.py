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
import threading
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HOST = "127.0.0.1"
PORT = int(os.environ.get("JUST_ASK_ASR_PORT", "8178"))
MODEL_SIZE = os.environ.get("JUST_ASK_WHISPER_MODEL", "small")
DEVICE = os.environ.get("JUST_ASK_ASR_DEVICE", "cpu")

_MODEL = None
_MODEL_STATE = "loading"  # loading | ready | error
_MODEL_ERROR = ""
_MODEL_LOCK = threading.Lock()
_INFER_LOCK = threading.Lock()


def load_model_background() -> None:
    global _MODEL, _MODEL_STATE, _MODEL_ERROR
    try:
        from faster_whisper import WhisperModel

        compute = "int8" if DEVICE in ("auto", "cpu") else "float16"
        dev = "cpu" if DEVICE == "auto" else DEVICE
        print(
            f"[Just Ask ASR] Pre-loading faster-whisper '{MODEL_SIZE}' ({dev}/{compute}) locally...",
            flush=True,
        )
        m = WhisperModel(MODEL_SIZE, device=dev, compute_type=compute)
        with _MODEL_LOCK:
            _MODEL = m
            _MODEL_STATE = "ready"
            _MODEL_ERROR = ""
        print("[Just Ask ASR] Model READY on http://127.0.0.1:8178 !", flush=True)
    except Exception as exc:
        with _MODEL_LOCK:
            _MODEL_STATE = "error"
            _MODEL_ERROR = f"{type(exc).__name__}: {exc}"
        print(f"[Just Ask ASR] Model load failed: {_MODEL_ERROR}", flush=True)
        traceback.print_exc()


class AsrHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *args) -> None:
        return

    def do_GET(self) -> None:
        if self.path == "/health":
            with _MODEL_LOCK:
                payload = {
                    "status": _MODEL_STATE,
                    "model": MODEL_SIZE,
                    "host": HOST,
                    "error": _MODEL_ERROR,
                }
            self._send_json(200, payload)
        else:
            self._send_json(404, {"error": "not found"})

    def do_POST(self) -> None:
        tmp_path = None
        try:
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length)
            req = json.loads(raw.decode("utf-8"))

            with _MODEL_LOCK:
                state = _MODEL_STATE
                err = _MODEL_ERROR
                model = _MODEL

            if state == "loading" or model is None:
                msg = f"ASR model failed to load: {err}" if state == "error" else "ASR model is still downloading/loading; please wait a moment"
                self._send_json(503, {"error": msg, "status": state})
                return

            wav_b64 = req.get("wav_b64", "")
            lang = req.get("language", "auto")
            hotwords = req.get("hotwords", "")

            if not wav_b64:
                self._send_json(400, {"error": "missing wav_b64"})
                return

            wav_bytes = base64.b64decode(wav_b64)
            fd, tmp_path = tempfile.mkstemp(suffix=".wav", prefix="just-ask-")
            with os.fdopen(fd, "wb") as f:
                f.write(wav_bytes)

            lang_arg = None if lang in ("", "auto") else lang
            with _INFER_LOCK:
                segments, info = model.transcribe(
                    tmp_path,
                    language=lang_arg,
                    beam_size=1,
                    vad_filter=True,
                    initial_prompt=hotwords or None,
                )
                text = " ".join(seg.text.strip() for seg in segments).strip()
                detected_lang = getattr(info, "language", lang or "en")

            self._send_json(200, {"text": text, "language": detected_lang})
        except Exception as exc:
            traceback.print_exc()
            self._send_json(500, {"error": f"{type(exc).__name__}: {exc}"})
        finally:
            if tmp_path and os.path.exists(tmp_path):
                try:
                    os.unlink(tmp_path)
                except OSError:
                    pass

    def _send_json(self, status: int, payload: dict) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)


def main() -> None:
    print(f"[Just Ask ASR] Starting on http://{HOST}:{PORT}/transcribe (model={MODEL_SIZE})", flush=True)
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
