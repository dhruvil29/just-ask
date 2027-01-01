#!/usr/bin/env python3
"""Just Ask — Native Desktop Application & Control Center (No Terminal Required!).

Features:
  - Sleek dark-mode native desktop interface (GTK3+Cairo on Linux; Tkinter fallback on macOS/Windows)
  - Full live voice control with real-time multilingual Activity & Telemetry Feed
  - Complete manual Settings for AI Providers, API keys (0600 ~/.config/just-ask/env),
    Languages (EN/HI/GU/PA + 99+), Execution Modes, ASR Speed, Safety & Privacy
  - Dedicated AI Cursor & Overlay Studio: customize AI mouse color, style, size,
    click ripples, smooth neon trail, action label bubble, and Floating Mini-HUD Pill!
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

APP_DIR = Path(__file__).resolve().parent
if str(APP_DIR) not in sys.path:
    sys.path.insert(0, str(APP_DIR))

CONFIG_DIR = (
    Path(os.environ.get("APPDATA", Path.home())) / "just-ask"
    if os.name == "nt"
    else Path.home() / ".config" / "just-ask"
)
SETTINGS_PATH = CONFIG_DIR / "settings.json"
ENV_PATH = CONFIG_DIR / "env"

DEFAULT_SETTINGS = {
    "mode": "drive",
    "language": "auto",
    "provider": "auto",
    "asr_mode": "auto",
    "whisper_model": "base",
    "wake_word": False,
    "endpoint_pause_ms": 420,
    "max_live_turns": 4,
    "privacy_shield": True,
    "prompt_injection_firewall": True,
    "require_confirmations": True,
    "cursor_overlay_enabled": True,
    "cursor_color": "#00E5FF",
    "cursor_style": "arrow_ring",
    "cursor_size": 34,
    "cursor_ripple": True,
    "cursor_trail": True,
    "cursor_label": True,
    "floating_hud": True,
}

COLOR_PRESETS = [
    ("Electric Cyan", "#00E5FF"),
    ("Neon Magenta", "#FF2E93"),
    ("Emerald Pulse", "#00E676"),
    ("Solar Amber", "#FFB300"),
    ("Crimson Laser", "#FF3D57"),
    ("Royal Violet", "#9D4EDD"),
]

PROVIDER_PRESETS = [
    ("Auto-Detect Fastest (Recommended)", "auto"),
    ("Groq Vision — Llama 4 Scout (Free, Fastest)", "groq:meta-llama/llama-4-scout-17b-16e-instruct"),
    ("Google Gemini 2.5 Flash (Free Vision)", "gemini:gemini-2.5-flash"),
    ("Local Ollama — Qwen2.5-VL 3B (100% Offline)", "ollama:qwen2.5vl:3b"),
    ("Local Ollama — Qwen2.5-VL 7B (100% Offline)", "ollama:qwen2.5vl:7b"),
    ("OpenRouter — Gemini 2.5 Flash", "openrouter:google/gemini-2.5-flash"),
    ("OpenAI — GPT-4o Mini", "openai:gpt-4o-mini"),
]

LANGUAGES = [
    ("Auto-Detect (Multilingual)", "auto"),
    ("English (en)", "en"),
    ("Hindi / Hinglish (hi)", "hi"),
    ("Gujarati / Gujlish (gu)", "gu"),
    ("Punjabi / Punglish (pa)", "pa"),
    ("Marathi (mr)", "mr"),
    ("Tamil (ta)", "ta"),
    ("Telugu (te)", "te"),
    ("Bengali (bn)", "bn"),
    ("Urdu (ur)", "ur"),
]

MODES = [
    ("Drive — Active Hands-Free Control", "drive"),
    ("Background — Accessibility-First", "background"),
    ("Guide — Point & Highlight Only (Never Clicks)", "guide"),
    ("Dry-Run — Preview Only (Safe Test)", "dry-run"),
]

CURSOR_STYLES = [
    ("Glowing AI Pointer + Aura Ring", "arrow_ring"),
    ("Precision Target Crosshair", "crosshair"),
    ("Minimal Pulse Orb + Halo", "dot_halo"),
    ("Dual Pointer + Action Tag", "dual_badge"),
]


def load_settings() -> dict:
    cfg = dict(DEFAULT_SETTINGS)
    if SETTINGS_PATH.is_file():
        try:
            loaded = json.loads(SETTINGS_PATH.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                cfg.update(loaded)
        except Exception:
            pass
    return cfg


def save_settings(cfg: dict) -> None:
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    try:
        os.chmod(CONFIG_DIR, 0o700)
    except OSError:
        pass
    SETTINGS_PATH.write_text(json.dumps(cfg, indent=2), encoding="utf-8")


def load_env_keys() -> dict[str, str]:
    keys = {
        "GROQ_API_KEY": "",
        "GEMINI_API_KEY": "",
        "OPENROUTER_API_KEY": "",
        "OPENAI_API_KEY": "",
        "JUST_ASK_ASR_MODE": "",
        "JUST_ASK_WHISPER_MODEL": "",
    }
    if ENV_PATH.is_file():
        try:
            for raw in ENV_PATH.read_text(encoding="utf-8").splitlines():
                line = raw.strip()
                if not line or line.startswith("#"):
                    continue
                if line.startswith("export "):
                    line = line[7:].strip()
                if "=" in line:
                    k, v = line.split("=", 1)
                    k = k.strip()
                    v = v.strip().strip('"').strip("'")
                    keys[k] = v
        except Exception:
            pass
    for k in list(keys.keys()):
        if not keys[k] and os.environ.get(k):
            keys[k] = os.environ[k]
    return keys


def save_env_keys(keys: dict[str, str]) -> None:
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    try:
        os.chmod(CONFIG_DIR, 0o700)
    except OSError:
        pass
    lines = ["# Just Ask private environment configuration (chmod 600)"]
    for k, v in keys.items():
        val = (v or "").strip()
        if val:
            lines.append(f"{k}={val}")
            os.environ[k] = val
    ENV_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")
    try:
        os.chmod(ENV_PATH, 0o600)
    except OSError:
        pass


def find_just_ask_binary() -> str:
    for p in (
        Path.home() / ".local" / "bin" / "just-ask",
        APP_DIR.parent / "target" / "release" / "just-ask",
        APP_DIR.parent / "target" / "debug" / "just-ask",
    ):
        if p.is_file() and os.access(p, os.X_OK):
            return str(p)
    found = shutil.which("just-ask")
    return found or "just-ask"


def check_asr_health() -> tuple[bool, str]:
    try:
        with urllib.request.urlopen("http://127.0.0.1:8178/health", timeout=1.5) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            st = data.get("status", "unknown")
            backend = data.get("backend") or data.get("model") or "local"
            return st in ("ready", "ok"), f"{st.upper()} ({backend})"
    except Exception:
        return False, "OFFLINE (click Restart ASR)"


DARK_CSS = b"""
window, .main-bg {
    background-color: #0D1117;
    color: #E6EDF3;
    font-family: Sans;
}
.header-bar {
    background-color: #131924;
    border-bottom: 1px solid #242E42;
    padding: 12px 18px;
}
.app-title {
    font-size: 20px;
    font-weight: 800;
    color: #FFFFFF;
}
.badge-pill {
    background-color: #1A2333;
    border: 1px solid #2D3B55;
    border-radius: 14px;
    padding: 4px 12px;
    font-size: 12px;
    font-weight: 700;
    color: #93C5FD;
}
.badge-ready {
    background-color: #0C2B1E;
    border: 1px solid #00E676;
    color: #4ADE80;
}
.badge-warn {
    background-color: #311F0A;
    border: 1px solid #FFB300;
    color: #FCD34D;
}
.badge-err {
    background-color: #331018;
    border: 1px solid #FF3D57;
    color: #FDA4AF;
}
.card {
    background-color: #151B26;
    border: 1px solid #253045;
    border-radius: 14px;
    padding: 14px 16px;
}
.card-title {
    font-size: 14px;
    font-weight: 700;
    color: #7DD3FC;
    margin-bottom: 6px;
}
.muted {
    color: #8B9BB4;
    font-size: 12px;
}
button {
    background-image: none;
    background-color: #1E293B;
    color: #F1F5F9;
    border: 1px solid #334155;
    border-radius: 10px;
    padding: 7px 14px;
    font-weight: 700;
}
button:hover {
    background-color: #29384F;
    border-color: #00E5FF;
}
button.btn-primary {
    background-color: #0284C7;
    border-color: #00E5FF;
    color: #FFFFFF;
}
button.btn-primary:hover {
    background-color: #0EA5E9;
}
button.btn-stop {
    background-color: #991B1B;
    border-color: #FF3D57;
    color: #FFFFFF;
}
button.btn-stop:hover {
    background-color: #DC2626;
}
button.btn-success {
    background-color: #047857;
    border-color: #00E676;
    color: #FFFFFF;
}
button.btn-success:hover {
    background-color: #059669;
}
entry, combobox button.combo {
    background-color: #0B0F16;
    color: #F8FAFC;
    border: 1px solid #334155;
    border-radius: 8px;
    padding: 6px 10px;
}
textview, textview text {
    background-color: #0A0E14;
    color: #DCE6F2;
    font-family: Monospace;
    font-size: 12px;
}
notebook header {
    background-color: #111621;
    border-bottom: 1px solid #242E42;
}
notebook tab {
    padding: 9px 18px;
    color: #94A3B8;
    font-weight: 700;
}
notebook tab:checked {
    color: #00E5FF;
    border-bottom: 3px solid #00E5FF;
}
"""


def run_gtk_app() -> None:
    import gi

    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk, GLib, Gtk
    from ai_cursor_overlay import AiCursorOverlayGTK, draw_ai_cursor_cairo, hex_to_rgb01

    css = Gtk.CssProvider()
    css.load_from_data(DARK_CSS)
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )

    class JustAskWindow(Gtk.Window):
        def __init__(self):
            super().__init__(title="Just Ask — Voice & Vision Desktop Agent")
            self.set_default_size(940, 700)
            self.set_position(Gtk.WindowPosition.CENTER)
            icon_path = APP_DIR / "just-ask-icon.svg"
            if icon_path.is_file():
                try:
                    self.set_icon_from_file(str(icon_path))
                except Exception:
                    pass

            self.settings = load_settings()
            self.env_keys = load_env_keys()
            self.binary = find_just_ask_binary()
            self.voice_proc: subprocess.Popen | None = None
            self.voice_running = False
            self._preview_phase = 0.0

            # Start the live transparent colored AI cursor overlay!
            self.overlay = AiCursorOverlayGTK(lambda: self.settings)

            root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
            root.get_style_context().add_class("main-bg")
            self.add(root)

            # ---- HEADER BAR ----
            header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            header.get_style_context().add_class("header-bar")
            root.pack_start(header, False, False, 0)

            title_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            lbl_title = Gtk.Label(label="Just Ask")
            lbl_title.set_xalign(0)
            lbl_title.get_style_context().add_class("app-title")
            lbl_sub = Gtk.Label(label="Free Voice & Vision Desktop Agent • EN / HI / GU / PA")
            lbl_sub.set_xalign(0)
            lbl_sub.get_style_context().add_class("muted")
            title_box.pack_start(lbl_title, False, False, 0)
            title_box.pack_start(lbl_sub, False, False, 0)
            header.pack_start(title_box, True, True, 0)

            self.status_badge = Gtk.Label(label="● IDLE")
            self.status_badge.get_style_context().add_class("badge-pill")
            header.pack_start(self.status_badge, False, False, 0)

            self.btn_voice = Gtk.Button(label="🎙  Start Voice")
            self.btn_voice.get_style_context().add_class("btn-success")
            self.btn_voice.connect("clicked", self.on_toggle_voice)
            header.pack_start(self.btn_voice, False, False, 0)

            btn_kill = Gtk.Button(label="⛔ STOP")
            btn_kill.get_style_context().add_class("btn-stop")
            btn_kill.connect("clicked", self.on_emergency_stop)
            header.pack_start(btn_kill, False, False, 0)

            # ---- NOTEBOOK TABS ----
            self.notebook = Gtk.Notebook()
            root.pack_start(self.notebook, True, True, 0)

            self.notebook.append_page(self._build_home_tab(), Gtk.Label(label="  Control Center  "))
            self.notebook.append_page(self._build_ai_voice_tab(), Gtk.Label(label="  AI & Voice Settings  "))
            self.notebook.append_page(self._build_cursor_tab(), Gtk.Label(label="  AI Cursor & Overlay  "))
            self.notebook.append_page(self._build_safety_diag_tab(), Gtk.Label(label="  Safety & Diagnostics  "))

            self.connect("destroy", self.on_close)
            GLib.timeout_add(40, self._animate_cursor_preview)
            GLib.timeout_add(4000, self._refresh_health_async)
            self._refresh_health_async()
            self.show_all()

        # ---------- TAB 1: CONTROL CENTER ----------
        def _build_home_tab(self):
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
            page.set_border_width(16)

            # Status Summary Row
            cards = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            page.pack_start(cards, False, False, 0)

            self.lbl_asr_status = self._make_stat_card(cards, "Voice ASR Server", "Checking 127.0.0.1:8178...")
            self.lbl_ai_status = self._make_stat_card(cards, "Connected AI Brain", self._describe_ai_brain())
            self.lbl_overlay_status = self._make_stat_card(
                cards,
                "Colored AI Cursor",
                f"{self.settings['cursor_color']} • {'Wayland LayerShell' if self.overlay.wayland_layer_shell else 'Desktop Overlay'}",
            )

            # Quick Command Bar
            cmd_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            cmd_card.get_style_context().add_class("card")
            t = Gtk.Label(label="Quick Command (Speak or Type in English, Hindi, Gujarati, or Punjabi)")
            t.set_xalign(0)
            t.get_style_context().add_class("card-title")
            cmd_card.pack_start(t, False, False, 0)

            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            self.cmd_entry = Gtk.Entry()
            self.cmd_entry.set_placeholder_text('Try: "open Chrome", "scroll down", "Jev ne shodho", "neeche scroll karo"...')
            self.cmd_entry.connect("activate", self.on_run_manual_command)
            row.pack_start(self.cmd_entry, True, True, 0)

            btn_run = Gtk.Button(label="⚡ Run Now")
            btn_run.get_style_context().add_class("btn-primary")
            btn_run.connect("clicked", self.on_run_manual_command)
            row.pack_start(btn_run, False, False, 0)

            btn_demo = Gtk.Button(label="🎯 Preview AI Cursor")
            btn_demo.connect("clicked", lambda _b: self.overlay.run_demo_preview())
            row.pack_start(btn_demo, False, False, 0)
            cmd_card.pack_start(row, False, False, 0)
            page.pack_start(cmd_card, False, False, 0)

            # Live Activity Feed
            log_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            log_card.get_style_context().add_class("card")
            hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            lt = Gtk.Label(label="Live Activity & Telemetry Feed")
            lt.set_xalign(0)
            lt.get_style_context().add_class("card-title")
            hdr.pack_start(lt, True, True, 0)
            btn_clr = Gtk.Button(label="Clear")
            btn_clr.connect("clicked", lambda _b: self.log_buf.set_text(""))
            hdr.pack_start(btn_clr, False, False, 0)
            log_card.pack_start(hdr, False, False, 0)

            sw = Gtk.ScrolledWindow()
            sw.set_min_content_height(300)
            self.log_view = Gtk.TextView()
            self.log_view.set_editable(False)
            self.log_view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            self.log_buf = self.log_view.get_buffer()
            sw.add(self.log_view)
            log_card.pack_start(sw, True, True, 0)
            page.pack_start(log_card, True, True, 0)

            self._append_log("Just Ask Desktop App ready! Click 'Start Voice' or type a command above.")
            return page

        def _make_stat_card(self, parent, title: str, initial: str):
            box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
            box.get_style_context().add_class("card")
            t = Gtk.Label(label=title)
            t.set_xalign(0)
            t.get_style_context().add_class("muted")
            v = Gtk.Label(label=initial)
            v.set_xalign(0)
            v.set_ellipsize(3)
            box.pack_start(t, False, False, 0)
            box.pack_start(v, False, False, 0)
            parent.pack_start(box, True, True, 0)
            return v

        # ---------- TAB 2: AI & VOICE SETTINGS ----------
        def _build_ai_voice_tab(self):
            sw = Gtk.ScrolledWindow()
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
            page.set_border_width(16)
            sw.add(page)

            # Execution & Voice Grid
            c1 = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
            c1.get_style_context().add_class("card")
            l1 = Gtk.Label(label="Voice & Execution Settings")
            l1.set_xalign(0)
            l1.get_style_context().add_class("card-title")
            c1.pack_start(l1, False, False, 0)

            grid = Gtk.Grid(column_spacing=16, row_spacing=10)
            c1.pack_start(grid, False, False, 0)

            self.cb_mode = self._make_combo(MODES, self.settings["mode"])
            self._grid_row(grid, 0, "Execution Mode:", self.cb_mode)

            self.cb_lang = self._make_combo(LANGUAGES, self.settings["language"])
            self._grid_row(grid, 1, "Voice Language:", self.cb_lang)

            self.cb_asr = self._make_combo(
                [
                    ("Auto (Free Groq ~150ms + Local Fallback)", "auto"),
                    ("100% Local Offline Whisper", "local"),
                    ("Groq Whisper Large-v3-Turbo (~150ms)", "groq"),
                ],
                self.settings.get("asr_mode", "auto"),
            )
            self._grid_row(grid, 2, "Speech-to-Text Engine:", self.cb_asr)

            self.cb_whisper = self._make_combo(
                [("tiny (Fastest Local CPU)", "tiny"), ("base (Balanced Multilingual)", "base"), ("small (Highest Local Accuracy)", "small")],
                self.settings.get("whisper_model", "base"),
            )
            self._grid_row(grid, 3, "Local Whisper Model:", self.cb_whisper)

            self.sw_wake = Gtk.Switch()
            self.sw_wake.set_active(bool(self.settings.get("wake_word", False)))
            self.sw_wake.set_halign(Gtk.Align.START)
            self._grid_row(grid, 4, 'Require Wake Word ("Just Ask" / "Suno"):', self.sw_wake)

            self.sp_turns = Gtk.SpinButton.new_with_range(1, 6, 1)
            self.sp_turns.set_value(int(self.settings.get("max_live_turns", 4)))
            self._grid_row(grid, 5, "Max Multi-Step Vision Turns:", self.sp_turns)

            page.pack_start(c1, False, False, 0)

            # AI Provider & API Keys Card
            c2 = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
            c2.get_style_context().add_class("card")
            l2 = Gtk.Label(label="AI Vision Brain & API Keys (Saved Privately chmod 600 in ~/.config/just-ask/env)")
            l2.set_xalign(0)
            l2.get_style_context().add_class("card-title")
            c2.pack_start(l2, False, False, 0)

            g2 = Gtk.Grid(column_spacing=16, row_spacing=10)
            c2.pack_start(g2, False, False, 0)

            self.cb_provider = self._make_combo(PROVIDER_PRESETS, self.settings.get("provider", "auto"))
            self.cb_provider.connect("changed", self._on_provider_preset_changed)
            self._grid_row(g2, 0, "AI Brain Preset:", self.cb_provider)

            self.ent_provider = Gtk.Entry()
            self.ent_provider.set_text(self.settings.get("provider", "auto"))
            self._grid_row(g2, 1, "Custom Provider Spec:", self.ent_provider)

            self.ent_groq = self._make_secret_entry(self.env_keys.get("GROQ_API_KEY", ""), "Free key from console.groq.com/keys (~150ms voice + Vision)")
            self._grid_row(g2, 2, "GROQ_API_KEY:", self.ent_groq)

            self.ent_gemini = self._make_secret_entry(self.env_keys.get("GEMINI_API_KEY", ""), "Free key from aistudio.google.com/apikey (Gemini 2.5 Flash)")
            self._grid_row(g2, 3, "GEMINI_API_KEY:", self.ent_gemini)

            self.ent_openrouter = self._make_secret_entry(self.env_keys.get("OPENROUTER_API_KEY", ""), "Optional OpenRouter key")
            self._grid_row(g2, 4, "OPENROUTER_API_KEY:", self.ent_openrouter)

            self.ent_openai = self._make_secret_entry(self.env_keys.get("OPENAI_API_KEY", ""), "Optional OpenAI key")
            self._grid_row(g2, 5, "OPENAI_API_KEY:", self.ent_openai)

            btn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
            btn_save = Gtk.Button(label="💾  Save & Apply All Settings")
            btn_save.get_style_context().add_class("btn-primary")
            btn_save.connect("clicked", self.on_save_all_settings)
            btn_row.pack_start(btn_save, False, False, 0)
            self.lbl_save_msg = Gtk.Label(label="")
            self.lbl_save_msg.get_style_context().add_class("muted")
            btn_row.pack_start(self.lbl_save_msg, False, False, 0)
            c2.pack_start(btn_row, False, False, 0)

            page.pack_start(c2, False, False, 0)
            return sw

        # ---------- TAB 3: AI CURSOR & OVERLAY STUDIO ----------
        def _build_cursor_tab(self):
            sw = Gtk.ScrolledWindow()
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
            page.set_border_width(16)
            sw.add(page)

            top_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=14)
            page.pack_start(top_row, False, False, 0)

            # Left: Live Vector Preview Canvas
            prev_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            prev_card.get_style_context().add_class("card")
            pt = Gtk.Label(label="Live AI Cursor Preview")
            pt.set_xalign(0)
            pt.get_style_context().add_class("card-title")
            prev_card.pack_start(pt, False, False, 0)

            self.cursor_preview_area = Gtk.DrawingArea()
            self.cursor_preview_area.set_size_request(300, 190)
            self.cursor_preview_area.connect("draw", self._on_draw_cursor_preview)
            prev_card.pack_start(self.cursor_preview_area, True, True, 0)

            btn_live_demo = Gtk.Button(label="🎯  Test AI Cursor Live on Screen!")
            btn_live_demo.get_style_context().add_class("btn-primary")
            btn_live_demo.connect("clicked", lambda _b: self.overlay.run_demo_preview())
            prev_card.pack_start(btn_live_demo, False, False, 0)
            top_row.pack_start(prev_card, False, False, 0)

            # Right: Color Swatches + Style Controls
            ctrl_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
            ctrl_card.get_style_context().add_class("card")
            ct = Gtk.Label(label="Customize AI Mouse Color & Visual Effects")
            ct.set_xalign(0)
            ct.get_style_context().add_class("card-title")
            ctrl_card.pack_start(ct, False, False, 0)

            # Color presets row
            sw_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            for name, hex_c in COLOR_PRESETS:
                b = Gtk.Button(label="●")
                b.set_tooltip_text(f"{name} ({hex_c})")
                c_css = Gtk.CssProvider()
                c_css.load_from_data(f"button {{ color: {hex_c}; font-size: 18px; padding: 4px 10px; }}".encode())
                b.get_style_context().add_provider(c_css, Gtk.STYLE_PROVIDER_PRIORITY_USER)
                b.connect("clicked", lambda _w, hx=hex_c: self._set_cursor_color(hx))
                sw_row.pack_start(b, False, False, 0)

            self.color_btn = Gtk.ColorButton()
            rgba = Gdk.RGBA()
            rgba.parse(self.settings["cursor_color"])
            self.color_btn.set_rgba(rgba)
            self.color_btn.set_tooltip_text("Pick any custom AI cursor color")
            self.color_btn.connect("color-set", self._on_custom_color_picked)
            sw_row.pack_start(self.color_btn, False, False, 0)
            ctrl_card.pack_start(sw_row, False, False, 0)

            g = Gtk.Grid(column_spacing=14, row_spacing=10)
            ctrl_card.pack_start(g, False, False, 0)

            self.sw_overlay = Gtk.Switch()
            self.sw_overlay.set_active(bool(self.settings["cursor_overlay_enabled"]))
            self.sw_overlay.set_halign(Gtk.Align.START)
            self.sw_overlay.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 0, "Show Colored AI Cursor Overlay:", self.sw_overlay)

            self.cb_cursor_style = self._make_combo(CURSOR_STYLES, self.settings["cursor_style"])
            self.cb_cursor_style.connect("changed", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 1, "AI Cursor Style:", self.cb_cursor_style)

            self.sc_cursor_size = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 20, 60, 2)
            self.sc_cursor_size.set_value(int(self.settings["cursor_size"]))
            self.sc_cursor_size.set_hexpand(True)
            self.sc_cursor_size.connect("value-changed", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 2, "AI Cursor Size (px):", self.sc_cursor_size)

            self.sw_ripple = Gtk.Switch()
            self.sw_ripple.set_active(bool(self.settings["cursor_ripple"]))
            self.sw_ripple.set_halign(Gtk.Align.START)
            self.sw_ripple.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 3, "Click Shockwave Ripples:", self.sw_ripple)

            self.sw_trail = Gtk.Switch()
            self.sw_trail.set_active(bool(self.settings["cursor_trail"]))
            self.sw_trail.set_halign(Gtk.Align.START)
            self.sw_trail.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 4, "Smooth Neon Glide Trail:", self.sw_trail)

            self.sw_label = Gtk.Switch()
            self.sw_label.set_active(bool(self.settings["cursor_label"]))
            self.sw_label.set_halign(Gtk.Align.START)
            self.sw_label.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 5, "Show Action Label Bubble:", self.sw_label)

            self.sw_hud = Gtk.Switch()
            self.sw_hud.set_active(bool(self.settings["floating_hud"]))
            self.sw_hud.set_halign(Gtk.Align.START)
            self.sw_hud.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 6, "Top Floating Mini-HUD Pill:", self.sw_hud)

            top_row.pack_start(ctrl_card, True, True, 0)
            return sw

        # ---------- TAB 4: SAFETY & DIAGNOSTICS ----------
        def _build_safety_diag_tab(self):
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
            page.set_border_width(16)

            c1 = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            c1.get_style_context().add_class("card")
            t1 = Gtk.Label(label="Privacy & Safety Controls")
            t1.set_xalign(0)
            t1.get_style_context().add_class("card-title")
            c1.pack_start(t1, False, False, 0)

            g = Gtk.Grid(column_spacing=16, row_spacing=8)
            c1.pack_start(g, False, False, 0)

            self.sw_privacy = Gtk.Switch()
            self.sw_privacy.set_active(bool(self.settings["privacy_shield"]))
            self.sw_privacy.set_halign(Gtk.Align.START)
            self._grid_row(g, 0, "Universal PrivacyShield (Blackout Passwords & Vaults):", self.sw_privacy)

            self.sw_pi = Gtk.Switch()
            self.sw_pi.set_active(bool(self.settings["prompt_injection_firewall"]))
            self.sw_pi.set_halign(Gtk.Align.START)
            self._grid_row(g, 1, "On-Screen Prompt-Injection Firewall:", self.sw_pi)

            self.sw_confirm = Gtk.Switch()
            self.sw_confirm.set_active(bool(self.settings["require_confirmations"]))
            self.sw_confirm.set_halign(Gtk.Align.START)
            self._grid_row(g, 2, "Require Confirmation (Send / Pay / Delete / Quit):", self.sw_confirm)

            btn_save_s = Gtk.Button(label="💾 Save Safety Settings")
            btn_save_s.get_style_context().add_class("btn-primary")
            btn_save_s.connect("clicked", self.on_save_all_settings)
            c1.pack_start(btn_save_s, False, False, 0)
            page.pack_start(c1, False, False, 0)

            # Tools & Diagnostics Card
            c2 = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            c2.get_style_context().add_class("card")
            t2 = Gtk.Label(label="System Health, Service Control & Benchmarks (Zero Terminal Needed)")
            t2.set_xalign(0)
            t2.get_style_context().add_class("card-title")
            c2.pack_start(t2, False, False, 0)

            b_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            for lbl, fn in (
                ("🔄 Restart ASR Service", self.on_restart_asr),
                ("🩺 Run System Doctor", lambda _b: self._run_cli_to_diag(["doctor"])),
                ("📊 Run Benchmark vs Skydive & Freefall", lambda _b: self._run_cli_to_diag(["bench"])),
            ):
                bt = Gtk.Button(label=lbl)
                bt.connect("clicked", fn)
                b_row.pack_start(bt, False, False, 0)
            c2.pack_start(b_row, False, False, 0)

            sw = Gtk.ScrolledWindow()
            sw.set_min_content_height(260)
            self.diag_view = Gtk.TextView()
            self.diag_view.set_editable(False)
            self.diag_view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            self.diag_buf = self.diag_view.get_buffer()
            sw.add(self.diag_view)
            c2.pack_start(sw, True, True, 0)
            page.pack_start(c2, True, True, 0)
            return page

        # ---------- HELPERS ----------
        def _make_combo(self, items: list[tuple[str, str]], selected_val: str):
            cb = Gtk.ComboBoxText()
            active_idx = 0
            for idx, (label, val) in enumerate(items):
                cb.append(val, label)
                if val == selected_val:
                    active_idx = idx
            cb.set_active(active_idx)
            cb.set_hexpand(True)
            return cb

        def _make_secret_entry(self, initial: str, placeholder: str):
            box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            ent = Gtk.Entry()
            ent.set_visibility(False)
            ent.set_text(initial)
            ent.set_placeholder_text(placeholder)
            ent.set_hexpand(True)
            btn = Gtk.ToggleButton(label="👁")
            btn.connect("toggled", lambda b, e=ent: e.set_visibility(b.get_active()))
            box.pack_start(ent, True, True, 0)
            box.pack_start(btn, False, False, 0)
            box._entry = ent
            return box

        def _grid_row(self, grid, row: int, label_text: str, widget):
            lbl = Gtk.Label(label=label_text)
            lbl.set_xalign(0)
            grid.attach(lbl, 0, row, 1, 1)
            grid.attach(widget, 1, row, 1, 1)

        def _describe_ai_brain(self) -> str:
            p = self.settings.get("provider", "auto")
            if p and p != "auto":
                return p
            if self.env_keys.get("GEMINI_API_KEY"):
                return "Auto → gemini:gemini-2.5-flash"
            if self.env_keys.get("GROQ_API_KEY"):
                return "Auto → groq:llama-4-scout (Vision)"
            if self.env_keys.get("OPENROUTER_API_KEY"):
                return "Auto → openrouter:gemini-2.5-flash"
            if self.env_keys.get("OPENAI_API_KEY"):
                return "Auto → openai:gpt-4o-mini"
            return "Instant Tier-0/1 (Add free Groq/Gemini key in Settings)"

        def _on_provider_preset_changed(self, cb):
            val = cb.get_active_id()
            if val:
                self.ent_provider.set_text(val)

        def _set_cursor_color(self, hex_c: str) -> None:
            self.settings["cursor_color"] = hex_c
            rgba = Gdk.RGBA()
            if rgba.parse(hex_c):
                self.color_btn.set_rgba(rgba)
            self._apply_cursor_live()

        def _on_custom_color_picked(self, btn) -> None:
            rgba = btn.get_rgba()
            hex_c = f"#{int(rgba.red * 255):02X}{int(rgba.green * 255):02X}{int(rgba.blue * 255):02X}"
            self.settings["cursor_color"] = hex_c
            self._apply_cursor_live()

        def _apply_cursor_live(self) -> None:
            self.settings["cursor_overlay_enabled"] = self.sw_overlay.get_active()
            self.settings["cursor_style"] = self.cb_cursor_style.get_active_id() or "arrow_ring"
            self.settings["cursor_size"] = int(self.sc_cursor_size.get_value())
            self.settings["cursor_ripple"] = self.sw_ripple.get_active()
            self.settings["cursor_trail"] = self.sw_trail.get_active()
            self.settings["cursor_label"] = self.sw_label.get_active()
            self.settings["floating_hud"] = self.sw_hud.get_active()
            save_settings(self.settings)
            self.lbl_overlay_status.set_text(
                f"{self.settings['cursor_color']} • {self.settings['cursor_style']}"
            )
            self.cursor_preview_area.queue_draw()

        def _animate_cursor_preview(self) -> bool:
            self._preview_phase += 0.04
            if self.notebook.get_current_page() == 2:
                self.cursor_preview_area.queue_draw()
            return True

        def _on_draw_cursor_preview(self, widget, cr) -> bool:
            alloc = widget.get_allocation()
            w, h = alloc.width, alloc.height
            # Dark blueprint grid background
            cr.set_source_rgb(0.055, 0.075, 0.115)
            cr.rectangle(0, 0, w, h)
            cr.fill()
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.05)
            cr.set_line_width(1.0)
            for gx in range(0, w, 24):
                cr.move_to(gx, 0)
                cr.line_to(gx, h)
            for gy in range(0, h, 24):
                cr.move_to(0, gy)
                cr.line_to(w, gy)
            cr.stroke()

            rgb = hex_to_rgb01(self.settings["cursor_color"])
            draw_ai_cursor_cairo(
                cr,
                w * 0.28,
                h * 0.44,
                float(self.settings["cursor_size"]),
                rgb,
                self.settings["cursor_style"],
                alpha=1.0,
                pulse_phase=self._preview_phase,
                label="Clicking Search" if self.settings.get("cursor_label", True) else "",
            )
            return False

        def on_save_all_settings(self, *_args) -> None:
            self.settings["mode"] = self.cb_mode.get_active_id() or "drive"
            self.settings["language"] = self.cb_lang.get_active_id() or "auto"
            self.settings["provider"] = self.ent_provider.get_text().strip() or "auto"
            self.settings["asr_mode"] = self.cb_asr.get_active_id() or "auto"
            self.settings["whisper_model"] = self.cb_whisper.get_active_id() or "base"
            self.settings["wake_word"] = self.sw_wake.get_active()
            self.settings["max_live_turns"] = int(self.sp_turns.get_value())
            self.settings["privacy_shield"] = self.sw_privacy.get_active()
            self.settings["prompt_injection_firewall"] = self.sw_pi.get_active()
            self.settings["require_confirmations"] = self.sw_confirm.get_active()
            self._apply_cursor_live()

            self.env_keys["GROQ_API_KEY"] = self.ent_groq._entry.get_text().strip()
            self.env_keys["GEMINI_API_KEY"] = self.ent_gemini._entry.get_text().strip()
            self.env_keys["OPENROUTER_API_KEY"] = self.ent_openrouter._entry.get_text().strip()
            self.env_keys["OPENAI_API_KEY"] = self.ent_openai._entry.get_text().strip()
            self.env_keys["JUST_ASK_ASR_MODE"] = self.settings["asr_mode"]
            self.env_keys["JUST_ASK_WHISPER_MODEL"] = self.settings["whisper_model"]
            save_env_keys(self.env_keys)

            self.lbl_ai_status.set_text(self._describe_ai_brain())
            self.lbl_save_msg.set_text("✓ Saved! Restarting ASR service to apply...")
            self._append_log("Settings saved to ~/.config/just-ask/settings.json & ~/.config/just-ask/env")
            self.on_restart_asr()

            if self.voice_running:
                self._stop_voice()
                GLib.timeout_add(400, self._start_voice)

        def _append_log(self, line: str) -> None:
            ts = time.strftime("%H:%M:%S")
            end = self.log_buf.get_end_iter()
            self.log_buf.insert(end, f"[{ts}] {line}\n")
            mark = self.log_buf.create_mark(None, self.log_buf.get_end_iter(), False)
            self.log_view.scroll_to_mark(mark, 0.0, False, 0.0, 0.0)

        def _set_badge(self, text: str, css_class: str = "") -> None:
            ctx = self.status_badge.get_style_context()
            for c in ("badge-ready", "badge-warn", "badge-err"):
                ctx.remove_class(c)
            if css_class:
                ctx.add_class(css_class)
            self.status_badge.set_text(text)

        def _refresh_health_async(self) -> bool:
            def worker():
                ok, msg = check_asr_health()
                GLib.idle_add(self.lbl_asr_status.set_text, ("✓ " if ok else "⚠ ") + msg)
            threading.Thread(target=worker, daemon=True).start()
            return True

        def on_toggle_voice(self, *_args) -> None:
            if self.voice_running:
                self._stop_voice()
            else:
                self._start_voice()

        def _start_voice(self) -> bool:
            if self.voice_running:
                return False
            cmd = [
                self.binary,
                "voice",
                "--json-events",
                "--mode",
                self.settings["mode"],
                "--lang",
                self.settings["language"],
            ]
            if self.settings.get("wake_word"):
                cmd.append("--wake-word")
            else:
                cmd.append("--no-wake-word")
            prov = self.settings.get("provider", "auto")
            if prov and prov != "auto":
                cmd.extend(["--provider", prov])

            try:
                self.voice_proc = subprocess.Popen(
                    cmd,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                    text=True,
                    bufsize=1,
                )
            except Exception as exc:
                self._append_log(f"Failed to start voice engine: {exc}")
                return False

            self.voice_running = True
            self.btn_voice.set_label("⏹  Stop Voice")
            self._set_badge("● STARTING VOICE...", "badge-warn")
            self._append_log(f"Voice engine started (mode={self.settings['mode']}, lang={self.settings['language']})")
            threading.Thread(target=self._read_voice_stdout, daemon=True).start()
            return False

        def _read_voice_stdout(self) -> None:
            proc = self.voice_proc
            if not proc or not proc.stdout:
                return
            for raw in proc.stdout:
                line = raw.strip()
                if not line:
                    continue
                try:
                    ev = json.loads(line)
                    GLib.idle_add(self._handle_voice_event, ev)
                except json.JSONDecodeError:
                    GLib.idle_add(self._append_log, line)
            GLib.idle_add(self._on_voice_exited)

        def _handle_voice_event(self, ev: dict) -> bool:
            kind = ev.get("event")
            if kind == "ai_brain":
                self.lbl_ai_status.set_text(ev.get("provider", ""))
            elif kind == "ready":
                self._set_badge(f"🎙 LISTENING ({ev.get('lang', 'auto')})", "badge-ready")
                self._append_log(f"Mic READY ({ev.get('mic')}) — speak in English, Hindi, Gujarati, Punjabi, or any language!")
            elif kind == "heard":
                self._append_log(
                    f"🎤 [{ev.get('lang')}] \"{ev.get('text')}\"  (ep={ev.get('ep_ms')}ms, asr={ev.get('asr_ms')}ms)"
                )
            elif kind == "result":
                ok = "OK" if ev.get("ok") else "BLOCKED/FAILED"
                self._append_log(
                    f"   → {ok} | {ev.get('tier')} | verified={ev.get('verified')} | overhead={ev.get('overhead_ms', 0):.1f}ms | actions={ev.get('actions')}"
                )
            elif kind == "needs_ai":
                self._append_log(
                    "   ⚠ Needs an AI Vision model for this open-ended request — add a free GROQ_API_KEY or GEMINI_API_KEY in 'AI & Voice Settings'!"
                )
            elif kind == "kill":
                self._set_badge("⛔ KILL-WORD TRIGGERED", "badge-err")
                self._append_log(f"⛔ Voice kill-word detected: \"{ev.get('text')}\" — stopped!")
            elif kind in ("warning", "error"):
                self._append_log(f"⚠ {ev.get('message')}")
            elif kind == "status":
                self._set_badge(f"● {ev.get('detail', 'Loading...')}", "badge-warn")
            return False

        def _on_voice_exited(self) -> bool:
            self.voice_running = False
            self.voice_proc = None
            self.btn_voice.set_label("🎙  Start Voice")
            self._set_badge("● IDLE")
            self.overlay.handle_event({"type": "state", "state": "idle", "detail": "Stopped"})
            return False

        def _stop_voice(self) -> None:
            if self.voice_proc is not None:
                try:
                    self.voice_proc.terminate()
                    self.voice_proc.wait(timeout=2)
                except Exception:
                    try:
                        self.voice_proc.kill()
                    except Exception:
                        pass
            self._on_voice_exited()

        def on_emergency_stop(self, *_args) -> None:
            self._stop_voice()
            self.overlay.handle_event({"type": "state", "state": "killed", "detail": "Stopped by user"})
            self._set_badge("⛔ STOPPED", "badge-err")
            self._append_log("⛔ Emergency STOP activated — all voice and desktop automation halted.")

        def on_run_manual_command(self, *_args) -> None:
            text = self.cmd_entry.get_text().strip()
            if not text:
                return
            self.cmd_entry.set_text("")
            self._append_log(f"⌨ Manual command: \"{text}\"")
            cmd = [self.binary, "run", "--live", "--mode", self.settings["mode"], text]
            prov = self.settings.get("provider", "auto")
            if prov and prov != "auto":
                cmd.extend(["--provider", prov])

            def worker():
                try:
                    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=35)
                    for ln in proc.stdout.splitlines():
                        if ln.strip() and not ln.startswith(("8-Clock", "Step |", "-----")):
                            GLib.idle_add(self._append_log, "   " + ln)
                except Exception as exc:
                    GLib.idle_add(self._append_log, f"   ⚠ Error: {exc}")
            threading.Thread(target=worker, daemon=True).start()

        def on_restart_asr(self, *_args) -> None:
            def worker():
                if shutil.which("systemctl"):
                    subprocess.run(["systemctl", "--user", "restart", "just-ask-asr.service"], check=False)
                time.sleep(1.5)
                ok, msg = check_asr_health()
                GLib.idle_add(self.lbl_asr_status.set_text, ("✓ " if ok else "⚠ ") + msg)
                GLib.idle_add(self.lbl_save_msg.set_text, f"✓ Settings applied | ASR: {msg}")
            threading.Thread(target=worker, daemon=True).start()

        def _run_cli_to_diag(self, cli_args: list[str]) -> None:
            self.diag_buf.set_text(f"Running `just-ask {' '.join(cli_args)}`...\n")
            def worker():
                try:
                    out = subprocess.check_output([self.binary, *cli_args], stderr=subprocess.STDOUT, text=True, timeout=45)
                except Exception as exc:
                    out = f"Error: {exc}"
                GLib.idle_add(self.diag_buf.set_text, out)
            threading.Thread(target=worker, daemon=True).start()

        def on_close(self, *_args) -> None:
            self._stop_voice()
            self.overlay.shutdown()
            Gtk.main_quit()

    win = JustAskWindow()
    Gtk.main()


def run_tk_fallback_app() -> None:
    """Cross-platform Tkinter fallback (macOS / Windows / minimal Linux without GTK3)."""
    import tkinter as tk
    from tkinter import colorchooser, ttk

    cfg = load_settings()
    env = load_env_keys()
    binary = find_just_ask_binary()

    root = tk.Tk()
    root.title("Just Ask — Desktop App")
    root.geometry("820x620")
    root.configure(bg="#0D1117")

    nb = ttk.Notebook(root)
    nb.pack(fill="both", expand=True, padx=10, pady=10)

    tab_home = tk.Frame(nb, bg="#0D1117")
    tab_set = tk.Frame(nb, bg="#0D1117")
    nb.add(tab_home, text="Control Center")
    nb.add(tab_set, text="Settings & AI Cursor")

    log = tk.Text(tab_home, bg="#0A0E14", fg="#E6EDF3", font=("Monospace", 10))
    log.pack(fill="both", expand=True, padx=10, pady=10)
    log.insert("end", "Just Ask Desktop App (Cross-OS Mode) ready!\n")

    cmd_var = tk.StringVar()
    bar = tk.Frame(tab_home, bg="#0D1117")
    bar.pack(fill="x", padx=10, pady=6)
    tk.Entry(bar, textvariable=cmd_var, bg="#151B26", fg="white").pack(side="left", fill="x", expand=True)

    def run_cmd():
        c = cmd_var.get().strip()
        if not c:
            return
        cmd_var.set("")
        out = subprocess.run([binary, "run", "--live", c], capture_output=True, text=True).stdout
        log.insert("end", f"> {c}\n{out}\n")

    tk.Button(bar, text="Run", command=run_cmd, bg="#0284C7", fg="white").pack(side="right", padx=6)

    def pick_color():
        chosen = colorchooser.askcolor(initialcolor=cfg["cursor_color"])[1]
        if chosen:
            cfg["cursor_color"] = chosen.upper()
            save_settings(cfg)
            log.insert("end", f"AI Cursor color set to {cfg['cursor_color']}\n")

    tk.Button(tab_set, text="Pick AI Cursor Color", command=pick_color, bg="#0284C7", fg="white").pack(pady=16)
    root.mainloop()


def main() -> None:
    try:
        run_gtk_app()
    except Exception as exc:
        if "--no-fallback" in sys.argv:
            raise
        print(f"[Just Ask GUI] GTK3 unavailable ({exc}); launching Tkinter fallback...", file=sys.stderr)
        run_tk_fallback_app()


if __name__ == "__main__":
    main()
