"""Ultra-low-latency loopback UDP broadcaster (127.0.0.1:8179) for Just Ask's
non-blocking Colored AI Cursor & Mini-HUD Pill overlay."""

from __future__ import annotations

import json
import socket

HUD_HOST = "127.0.0.1"
HUD_PORT = 8179

_SOCK: socket.socket | None = None


def _get_sock() -> socket.socket | None:
    global _SOCK
    if _SOCK is None:
        try:
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            s.setblocking(False)
            _SOCK = s
        except OSError:
            return None
    return _SOCK


def emit_cursor(kind: str, x: int = -1, y: int = -1, label: str = "") -> None:
    sock = _get_sock()
    if sock is None:
        return
    try:
        payload = json.dumps({"type": "cursor", "kind": kind, "x": int(x), "y": int(y), "label": label}).encode("utf-8")
        sock.sendto(payload, (HUD_HOST, HUD_PORT))
    except OSError:
        pass


def emit_state(state: str, detail: str = "") -> None:
    sock = _get_sock()
    if sock is None:
        return
    try:
        payload = json.dumps({"type": "state", "state": state, "detail": detail}).encode("utf-8")
        sock.sendto(payload, (HUD_HOST, HUD_PORT))
    except OSError:
        pass
