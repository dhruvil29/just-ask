#!/usr/bin/env python3
"""Just Ask v3.0 — Native Multi-Model Desktop Application (No Terminal Required!).

Built on MIT-licensed Freefall's core + Just Ask's Multi-Model Pool & Failover Router
+ 100% Non-Blocking Colored AI Cursor Overlay (Wayland & X11 safe!).

Features:
  - Control Center: Start/Stop Voice + Quick Command Bar + Live Model Routing Feed
  - AI Models (Multi-Model Pool): Add UNLIMITED AI models across Groq, Gemini,
    Gemini Computer Use, Claude, OpenAI, OpenRouter, DeepSeek, Grok, Mistral,
    Together, Fireworks, Ollama, LM Studio, or custom URLs; reorder priority;
    choose Failover / Smart Escalate / Fastest / Round-Robin; live Test button!
  - AI Cursor & Overlay Studio: Customize AI pointer color (any RGB), 4 styles,
    size, ripples, labels, and Mini-HUD pill — NEVER fullscreen, NEVER freezes clicks!
  - Voice, Safety & Diagnostics: Multilingual EN/HI/GU/PA, execution mode, safety
    controls, and Linux xdg-desktop-portal status.
"""

from __future__ import annotations

import asyncio
import json
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

from .config import Config, split_spec
from .cursor_events import emit_cursor, emit_state
from .model_pool import (
    CONFIG_DIR,
    MODEL_CATALOG,
    MODEL_ROLES,
    ROUTING_STRATEGIES,
    ModelEntry,
    ModelPool,
    discover_available_models,
    load_pool,
    save_pool,
)

SETTINGS_PATH = CONFIG_DIR / "settings.json"
ENV_PATH = CONFIG_DIR / "env"

DEFAULT_SETTINGS = {
    "mode": "drive",
    "language": "auto",
    "wake_word": False,
    "privacy_shield": True,
    "require_confirmations": True,
    "cursor_overlay_enabled": True,
    "cursor_color": "#00E5FF",
    "cursor_style": "arrow_ring",
    "cursor_size": 34,
    "cursor_ripple": True,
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

STRATEGY_LABELS = [
    ("Failover Cascade (Primary -> Backup #2 -> #3 -> Local)", "failover"),
    ("Smart Escalate (Fast Model Turn 1 -> Smart Model Complex)", "smart_escalate"),
    ("Fastest Latency (Auto-Route by Live TTFT Speed)", "fastest"),
    ("Round-Robin (Multiply Free-Tier Quotas Across Models)", "round_robin"),
]

MODES = [
    ("Drive — Active Hands-Free Control", "drive"),
    ("Background — Accessibility-First", "background"),
    ("Guide — Point & Highlight Only (Never Clicks)", "guide"),
    ("Dry-Run — Preview Only (Safe Test)", "dry-run"),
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
]

CURSOR_STYLES = [
    ("Glowing AI Pointer + Aura Ring", "arrow_ring"),
    ("Precision Target Crosshair", "crosshair"),
    ("Minimal Pulse Orb + Halo", "dot_halo"),
    ("Dual Pointer + Action Tag", "dual_badge"),
]

VENDOR_KEY_ENV = {
    "groq": "GROQ_API_KEY",
    "gemini": "GEMINI_API_KEY",
    "gemini-computer-use": "GEMINI_API_KEY",
    "gemini-live": "GEMINI_API_KEY",
    "google": "GEMINI_API_KEY",
    "anthropic": "ANTHROPIC_API_KEY",
    "claude": "ANTHROPIC_API_KEY",
    "openrouter": "OPENROUTER_API_KEY",
    "openai": "OPENAI_API_KEY",
    "deepseek": "DEEPSEEK_API_KEY",
    "xai": "XAI_API_KEY",
    "grok": "XAI_API_KEY",
    "mistral": "MISTRAL_API_KEY",
    "together": "TOGETHER_API_KEY",
    "fireworks": "FIREWORKS_API_KEY",
    "nvidia": "NVIDIA_API_KEY",
    "openai-compatible": "OPENAI_COMPATIBLE_API_KEY",
}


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


def load_env_file() -> dict[str, str]:
    out: dict[str, str] = {}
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
                    k, v = k.strip(), v.strip().strip('"').strip("'")
                    if k:
                        out[k] = v
        except OSError:
            pass
    return out


def upsert_env_key(env_name: str, value: str) -> None:
    if not env_name or not value.strip():
        return
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    try:
        os.chmod(CONFIG_DIR, 0o700)
    except OSError:
        pass
    data = load_env_file()
    data[env_name.strip()] = value.strip()
    os.environ[env_name.strip()] = value.strip()
    lines = ["# Just Ask private API keys (chmod 600)"]
    for k, v in sorted(data.items()):
        if v.strip():
            lines.append(f"{k}={v.strip()}")
    ENV_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")
    try:
        os.chmod(ENV_PATH, 0o600)
    except OSError:
        pass


def find_just_ask_cli() -> list[str]:
    for cand in (
        Path.home() / ".local" / "bin" / "just-ask",
        Path.home() / ".local" / "share" / "just-ask" / "venv" / "bin" / "just-ask",
    ):
        if cand.is_file() and os.access(cand, os.X_OK):
            return [str(cand)]
    if found := shutil.which("just-ask"):
        return [found]
    return [sys.executable, "-m", "just_ask"]


def find_icon_path() -> Path | None:
    for p in (
        Path.home() / ".local" / "share" / "icons" / "hicolor" / "scalable" / "apps" / "just-ask.svg",
        Path(__file__).resolve().parents[2] / "assets" / "just-ask-icon.svg",
    ):
        if p.is_file():
            return p
    return None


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
.model-row {
    background-color: #101620;
    border: 1px solid #243044;
    border-radius: 10px;
    padding: 8px 12px;
}
.card-title {
    font-size: 14px;
    font-weight: 700;
    color: #7DD3FC;
    margin-bottom: 4px;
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
    border-radius: 9px;
    padding: 6px 13px;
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
button.btn-success {
    background-color: #047857;
    border-color: #00E676;
    color: #FFFFFF;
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
    padding: 9px 16px;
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

    from .cursor_overlay import AiCursorOverlayGTK, draw_ai_cursor_cairo, hex_to_rgb01

    css = Gtk.CssProvider()
    css.load_from_data(DARK_CSS)
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )

    class JustAskAppWindow(Gtk.Window):
        def __init__(self):
            super().__init__(title="Just Ask v3.0 — Multi-Model Voice & Vision Agent")
            self.set_default_size(980, 730)
            self.set_position(Gtk.WindowPosition.CENTER)
            if icon := find_icon_path():
                try:
                    self.set_icon_from_file(str(icon))
                except Exception:
                    pass

            self.settings = load_settings()
            self.pool: ModelPool = load_pool()
            self.cli_cmd = find_just_ask_cli()
            self.agent_proc: subprocess.Popen | None = None
            self.agent_running = False
            self._preview_phase = 0.0

            # 100% NON-BLOCKING tiny colored AI cursor popup (HIDDEN when idle!)
            self.overlay = AiCursorOverlayGTK(lambda: self.settings)

            root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
            root.get_style_context().add_class("main-bg")
            self.add(root)

            # ---- HEADER BAR ----
            header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            header.get_style_context().add_class("header-bar")
            root.pack_start(header, False, False, 0)

            tbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            lt = Gtk.Label(label="Just Ask")
            lt.set_xalign(0)
            lt.get_style_context().add_class("app-title")
            ls = Gtk.Label(label="Multi-Model Voice & Vision Desktop Agent • Wayland Portal + X11 + Multi-AI Failover")
            ls.set_xalign(0)
            ls.get_style_context().add_class("muted")
            tbox.pack_start(lt, False, False, 0)
            tbox.pack_start(ls, False, False, 0)
            header.pack_start(tbox, True, True, 0)

            self.status_badge = Gtk.Label(label="● IDLE")
            self.status_badge.get_style_context().add_class("badge-pill")
            header.pack_start(self.status_badge, False, False, 0)

            self.btn_voice = Gtk.Button(label="🎙  Start Agent")
            self.btn_voice.get_style_context().add_class("btn-success")
            self.btn_voice.connect("clicked", self.on_toggle_agent)
            header.pack_start(self.btn_voice, False, False, 0)

            btn_stop = Gtk.Button(label="⛔ STOP")
            btn_stop.get_style_context().add_class("btn-stop")
            btn_stop.connect("clicked", self.on_emergency_stop)
            header.pack_start(btn_stop, False, False, 0)

            # ---- NOTEBOOK ----
            self.notebook = Gtk.Notebook()
            root.pack_start(self.notebook, True, True, 0)

            self.notebook.append_page(self._build_home_tab(), Gtk.Label(label="  Control Center  "))
            self.notebook.append_page(self._build_models_tab(), Gtk.Label(label="  AI Models (Multi-Model)  "))
            self.notebook.append_page(self._build_cursor_tab(), Gtk.Label(label="  AI Cursor & Overlay  "))
            self.notebook.append_page(self._build_voice_safety_tab(), Gtk.Label(label="  Voice, Safety & System  "))

            self.connect("destroy", self.on_close)
            GLib.timeout_add(45, self._animate_cursor_preview)
            self._refresh_summary_cards()
            self.show_all()

        # ---------- TAB 1: CONTROL CENTER ----------
        def _build_home_tab(self):
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
            page.set_border_width(16)

            cards = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            page.pack_start(cards, False, False, 0)

            self.lbl_pool_card = self._make_stat_card(cards, "Multi-Model AI Pool", "Loading...")
            self.lbl_os_card = self._make_stat_card(cards, "Linux Wayland / OS Driver", self._detect_os_driver())
            self.lbl_cursor_card = self._make_stat_card(cards, "Colored AI Cursor", "Non-blocking • Hidden when idle")

            cmd_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            cmd_card.get_style_context().add_class("card")
            ct = Gtk.Label(label="Run Any Task (English, Hindi, Gujarati, Punjabi — Routes Across Your AI Model Pool)")
            ct.set_xalign(0)
            ct.get_style_context().add_class("card-title")
            cmd_card.pack_start(ct, False, False, 0)

            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            self.cmd_entry = Gtk.Entry()
            self.cmd_entry.set_placeholder_text('Try: "open YouTube", "scroll down", "Chrome kholo", or any complex multi-step task...')
            self.cmd_entry.connect("activate", self.on_run_command)
            row.pack_start(self.cmd_entry, True, True, 0)

            btn_run = Gtk.Button(label="⚡ Run Now")
            btn_run.get_style_context().add_class("btn-primary")
            btn_run.connect("clicked", self.on_run_command)
            row.pack_start(btn_run, False, False, 0)

            btn_prev = Gtk.Button(label="🎯 Preview AI Cursor")
            btn_prev.connect("clicked", lambda _b: self.overlay.run_demo_preview())
            row.pack_start(btn_prev, False, False, 0)
            cmd_card.pack_start(row, False, False, 0)
            page.pack_start(cmd_card, False, False, 0)

            log_card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            log_card.get_style_context().add_class("card")
            lhdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            lt = Gtk.Label(label="Live Activity & Multi-Model Routing Feed")
            lt.set_xalign(0)
            lt.get_style_context().add_class("card-title")
            lhdr.pack_start(lt, True, True, 0)
            bclr = Gtk.Button(label="Clear")
            bclr.connect("clicked", lambda _b: self.log_buf.set_text(""))
            lhdr.pack_start(bclr, False, False, 0)
            log_card.pack_start(lhdr, False, False, 0)

            sw = Gtk.ScrolledWindow()
            sw.set_min_content_height(310)
            self.log_view = Gtk.TextView()
            self.log_view.set_editable(False)
            self.log_view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            self.log_buf = self.log_view.get_buffer()
            sw.add(self.log_view)
            log_card.pack_start(sw, True, True, 0)
            page.pack_start(log_card, True, True, 0)

            self._append_log("Just Ask v3.0 ready! Add multiple AI models in 'AI Models (Multi-Model)' or type a command above.")
            return page

        # ---------- TAB 2: MULTI-MODEL MANAGER ----------
        def _build_models_tab(self):
            sw = Gtk.ScrolledWindow()
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
            page.set_border_width(16)
            sw.add(page)

            # Strategy selector card
            scard = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            scard.get_style_context().add_class("card")
            st = Gtk.Label(label="Multi-Model Routing Strategy (Use Multiple AI Models Together!)")
            st.set_xalign(0)
            st.get_style_context().add_class("card-title")
            scard.pack_start(st, False, False, 0)

            srow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
            self.cb_strategy = self._make_combo(STRATEGY_LABELS, self.pool.strategy)
            self.cb_strategy.connect("changed", self.on_strategy_changed)
            srow.pack_start(self.cb_strategy, True, True, 0)

            btn_auto = Gtk.Button(label="🔍 Auto-Discover Configured Keys & Ollama")
            btn_auto.connect("clicked", self.on_auto_discover_models)
            srow.pack_start(btn_auto, False, False, 0)
            scard.pack_start(srow, False, False, 0)
            page.pack_start(scard, False, False, 0)

            # Active pool list card
            lcard = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            lcard.get_style_context().add_class("card")
            lt = Gtk.Label(label="Your Active AI Model Pool (Ordered by Priority — Auto-Failover Supported)")
            lt.set_xalign(0)
            lt.get_style_context().add_class("card-title")
            lcard.pack_start(lt, False, False, 0)

            self.models_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            lcard.pack_start(self.models_list_box, False, False, 0)
            page.pack_start(lcard, False, False, 0)

            # Add Model card
            acard = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
            acard.get_style_context().add_class("card")
            at = Gtk.Label(label="Add Any AI Model to Pool (Cloud Free-Tier, Frontier, Local Ollama/LM Studio, or Custom Endpoint)")
            at.set_xalign(0)
            at.get_style_context().add_class("card-title")
            acard.pack_start(at, False, False, 0)

            g = Gtk.Grid(column_spacing=14, row_spacing=8)
            acard.pack_start(g, False, False, 0)

            preset_items = [(item["name"], str(i)) for i, item in enumerate(MODEL_CATALOG)]
            self.cb_catalog = self._make_combo(preset_items, "0")
            self.cb_catalog.connect("changed", self.on_catalog_selected)
            self._grid_row(g, 0, "Quick Model Preset:", self.cb_catalog)

            self.ent_m_name = Gtk.Entry()
            self.ent_m_name.set_text(MODEL_CATALOG[0]["name"])
            self._grid_row(g, 1, "Display Name:", self.ent_m_name)

            self.ent_m_spec = Gtk.Entry()
            self.ent_m_spec.set_text(MODEL_CATALOG[0]["spec"])
            self._grid_row(g, 2, "Provider:Model Spec:", self.ent_m_spec)

            self.cb_m_role = self._make_combo(
                [
                    ("All Tasks (General Purpose)", "all"),
                    ("Fast (Turn 1 / Instant Clicks)", "fast"),
                    ("Smart (Complex Multi-Step Escalation)", "smart"),
                    ("Vision Priority", "vision"),
                ],
                MODEL_CATALOG[0]["role"],
            )
            self._grid_row(g, 3, "Routing Role:", self.cb_m_role)

            self.ent_m_url = Gtk.Entry()
            self.ent_m_url.set_placeholder_text("Optional custom OpenAI-compatible Base URL (leave empty for default)")
            self._grid_row(g, 4, "Custom Base URL (Optional):", self.ent_m_url)

            self.ent_m_key = self._make_secret_entry("", "Optional API key (saved privately chmod 600 in ~/.config/just-ask/env)")
            self._grid_row(g, 5, "API Key (if not already saved):", self.ent_m_key)

            arow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
            btn_add = Gtk.Button(label="➕  Add Model to Pool")
            btn_add.get_style_context().add_class("btn-primary")
            btn_add.connect("clicked", self.on_add_model)
            arow.pack_start(btn_add, False, False, 0)
            self.lbl_model_msg = Gtk.Label(label="")
            self.lbl_model_msg.get_style_context().add_class("muted")
            arow.pack_start(self.lbl_model_msg, False, False, 0)
            acard.pack_start(arow, False, False, 0)
            page.pack_start(acard, False, False, 0)

            self._rebuild_models_list()
            return sw

        def _rebuild_models_list(self) -> None:
            for child in self.models_list_box.get_children():
                self.models_list_box.remove(child)

            if not self.pool.models:
                empty = Gtk.Label(
                    label="No models added yet — pick a preset below and click 'Add Model to Pool', or click 'Auto-Discover'!"
                )
                empty.set_xalign(0)
                empty.get_style_context().add_class("muted")
                self.models_list_box.pack_start(empty, False, False, 4)
            else:
                cfg = Config()
                for idx, entry in enumerate(self.pool.models):
                    row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
                    row.get_style_context().add_class("model-row")

                    sw = Gtk.Switch()
                    sw.set_active(entry.enabled)
                    sw.set_valign(Gtk.Align.CENTER)
                    sw.connect("notify::active", self._make_toggle_cb(entry.id))
                    row.pack_start(sw, False, False, 0)

                    info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
                    vendor, _ = split_spec(entry.spec)
                    key_ok = vendor in ("ollama", "lmstudio", "vllm", "fake") or bool(cfg.api_key("xai" if vendor == "grok" else vendor))
                    key_tag = "✓ Key OK" if key_ok else "⚠ Add Key"
                    t1 = Gtk.Label(label=f"#{idx + 1}  {entry.display_name()}  [{entry.role.upper()}]")
                    t1.set_xalign(0)
                    t2 = Gtk.Label(label=f"{entry.spec}   •   {key_tag}" + (f"   •   {entry.base_url}" if entry.base_url else ""))
                    t2.set_xalign(0)
                    t2.get_style_context().add_class("muted")
                    info.pack_start(t1, False, False, 0)
                    info.pack_start(t2, False, False, 0)
                    row.pack_start(info, True, True, 0)

                    b_up = Gtk.Button(label="▲")
                    b_up.set_tooltip_text("Higher priority")
                    b_up.connect("clicked", lambda _b, eid=entry.id: self._move_model(eid, -1))
                    row.pack_start(b_up, False, False, 0)

                    b_dn = Gtk.Button(label="▼")
                    b_dn.set_tooltip_text("Lower priority")
                    b_dn.connect("clicked", lambda _b, eid=entry.id: self._move_model(eid, 1))
                    row.pack_start(b_dn, False, False, 0)

                    b_test = Gtk.Button(label="⚡ Test")
                    b_test.connect("clicked", lambda _b, ent=entry: self._test_single_model(ent))
                    row.pack_start(b_test, False, False, 0)

                    b_del = Gtk.Button(label="✕")
                    b_del.get_style_context().add_class("btn-stop")
                    b_del.connect("clicked", lambda _b, eid=entry.id: self._delete_model(eid))
                    row.pack_start(b_del, False, False, 0)

                    self.models_list_box.pack_start(row, False, False, 0)

            self.models_list_box.show_all()
            self._refresh_summary_cards()

        def _make_toggle_cb(self, entry_id: str):
            def cb(switch, _param):
                for m in self.pool.models:
                    if m.id == entry_id:
                        m.enabled = switch.get_active()
                save_pool(self.pool)
                self._refresh_summary_cards()
            return cb

        def _move_model(self, entry_id: str, delta: int) -> None:
            if self.pool.move(entry_id, delta):
                save_pool(self.pool)
                self._rebuild_models_list()

        def _delete_model(self, entry_id: str) -> None:
            if self.pool.remove(entry_id):
                save_pool(self.pool)
                self._rebuild_models_list()

        def on_strategy_changed(self, cb) -> None:
            val = cb.get_active_id()
            if val in ROUTING_STRATEGIES:
                self.pool.strategy = val
                save_pool(self.pool)
                self._refresh_summary_cards()

        def on_catalog_selected(self, cb) -> None:
            try:
                idx = int(cb.get_active_id() or "0")
                item = MODEL_CATALOG[idx]
                self.ent_m_name.set_text(item["name"])
                self.ent_m_spec.set_text(item["spec"])
                self.cb_m_role.set_active_id(item["role"])
            except Exception:
                pass

        def on_add_model(self, *_args) -> None:
            spec = self.ent_m_spec.get_text().strip()
            if ":" not in spec:
                self.lbl_model_msg.set_text("⚠ Spec must be vendor:model (e.g. groq:meta-llama/llama-4-scout-17b-16e-instruct)")
                return
            name = self.ent_m_name.get_text().strip() or spec
            role = self.cb_m_role.get_active_id() or "all"
            base_url = self.ent_m_url.get_text().strip()
            key_val = self.ent_m_key._entry.get_text().strip()

            vendor, _ = split_spec(spec)
            env_name = VENDOR_KEY_ENV.get(vendor, "")
            if key_val and env_name:
                upsert_env_key(env_name, key_val)
                self.ent_m_key._entry.set_text("")

            entry = ModelEntry(spec=spec, name=name, role=role, enabled=True, base_url=base_url)
            self.pool.add(entry)
            save_pool(self.pool)
            self._rebuild_models_list()
            self.lbl_model_msg.set_text(f"✓ Added {name} to your Multi-Model Pool!")
            self._append_log(f"➕ Added AI model to pool: {spec} (role={role})")

        def on_auto_discover_models(self, *_args) -> None:
            found = discover_available_models(Config())
            existing_specs = {m.spec for m in self.pool.models}
            added = 0
            for item in found:
                if item.spec not in existing_specs:
                    self.pool.add(item)
                    added += 1
            save_pool(self.pool)
            self._rebuild_models_list()
            self.lbl_model_msg.set_text(
                f"✓ Auto-discovered {added} new model(s) ({len(self.pool.enabled_models())} total active)"
            )

        def _test_single_model(self, entry: ModelEntry) -> None:
            self.lbl_model_msg.set_text(f"Testing {entry.spec}...")
            self._append_log(f"⚡ Testing AI model: {entry.spec}...")

            def worker():
                t0 = time.monotonic()
                try:
                    from .providers.multi import MultiModelProvider
                    from .types import Message

                    prov = MultiModelProvider([entry], Config(), strategy="failover")

                    async def ping():
                        chunks = []
                        async for d in prov.stream([Message("user", 'Reply with exactly: say "Just Ask ready"')], max_tokens=32):
                            chunks.append(d)
                        return "".join(chunks).strip()

                    reply = asyncio.run(ping())
                    ms = int((time.monotonic() - t0) * 1000)
                    msg = f"✓ {entry.spec} responded in {ms} ms: {reply[:80]}"
                except Exception as exc:
                    msg = f"⚠ {entry.spec} failed: {exc}"
                GLib.idle_add(self.lbl_model_msg.set_text, msg)
                GLib.idle_add(self._append_log, msg)

            threading.Thread(target=worker, daemon=True).start()

        # ---------- TAB 3: AI CURSOR & OVERLAY STUDIO ----------
        def _build_cursor_tab(self):
            sw = Gtk.ScrolledWindow()
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
            page.set_border_width(16)
            sw.add(page)

            top_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=14)
            page.pack_start(top_row, False, False, 0)

            pcard = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            pcard.get_style_context().add_class("card")
            pt = Gtk.Label(label="Live AI Cursor Preview (100% Non-Blocking on Wayland & X11)")
            pt.set_xalign(0)
            pt.get_style_context().add_class("card-title")
            pcard.pack_start(pt, False, False, 0)

            self.cursor_preview_area = Gtk.DrawingArea()
            self.cursor_preview_area.set_size_request(300, 190)
            self.cursor_preview_area.connect("draw", self._on_draw_cursor_preview)
            pcard.pack_start(self.cursor_preview_area, True, True, 0)

            btn_demo = Gtk.Button(label="🎯  Test AI Cursor Live on Screen!")
            btn_demo.get_style_context().add_class("btn-primary")
            btn_demo.connect("clicked", lambda _b: self.overlay.run_demo_preview())
            pcard.pack_start(btn_demo, False, False, 0)
            top_row.pack_start(pcard, False, False, 0)

            ccard = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
            ccard.get_style_context().add_class("card")
            ct = Gtk.Label(label="Customize AI Mouse Color, Pointer Style & Visual Effects")
            ct.set_xalign(0)
            ct.get_style_context().add_class("card-title")
            ccard.pack_start(ct, False, False, 0)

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
            self.color_btn.connect("color-set", self._on_custom_color_picked)
            sw_row.pack_start(self.color_btn, False, False, 0)
            ccard.pack_start(sw_row, False, False, 0)

            g = Gtk.Grid(column_spacing=14, row_spacing=10)
            ccard.pack_start(g, False, False, 0)

            self.sw_overlay = Gtk.Switch()
            self.sw_overlay.set_active(bool(self.settings["cursor_overlay_enabled"]))
            self.sw_overlay.set_halign(Gtk.Align.START)
            self.sw_overlay.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 0, "Show Colored AI Cursor During Actions:", self.sw_overlay)

            self.cb_cursor_style = self._make_combo(CURSOR_STYLES, self.settings["cursor_style"])
            self.cb_cursor_style.connect("changed", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 1, "AI Cursor Style:", self.cb_cursor_style)

            self.sc_cursor_size = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 20, 48, 2)
            self.sc_cursor_size.set_value(int(self.settings["cursor_size"]))
            self.sc_cursor_size.set_hexpand(True)
            self.sc_cursor_size.connect("value-changed", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 2, "AI Cursor Size (px):", self.sc_cursor_size)

            self.sw_ripple = Gtk.Switch()
            self.sw_ripple.set_active(bool(self.settings["cursor_ripple"]))
            self.sw_ripple.set_halign(Gtk.Align.START)
            self.sw_ripple.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 3, "Click Shockwave Ripple:", self.sw_ripple)

            self.sw_label = Gtk.Switch()
            self.sw_label.set_active(bool(self.settings["cursor_label"]))
            self.sw_label.set_halign(Gtk.Align.START)
            self.sw_label.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 4, "Action Label Pill:", self.sw_label)

            self.sw_hud = Gtk.Switch()
            self.sw_hud.set_active(bool(self.settings["floating_hud"]))
            self.sw_hud.set_halign(Gtk.Align.START)
            self.sw_hud.connect("notify::active", lambda *_: self._apply_cursor_live())
            self._grid_row(g, 5, "Top Mini-HUD Pill (Only When Active):", self.sw_hud)

            top_row.pack_start(ccard, True, True, 0)
            return sw

        # ---------- TAB 4: VOICE, SAFETY & SYSTEM ----------
        def _build_voice_safety_tab(self):
            page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
            page.set_border_width(16)

            c1 = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
            c1.get_style_context().add_class("card")
            t1 = Gtk.Label(label="Voice, Language & Safety Settings")
            t1.set_xalign(0)
            t1.get_style_context().add_class("card-title")
            c1.pack_start(t1, False, False, 0)

            g = Gtk.Grid(column_spacing=16, row_spacing=10)
            c1.pack_start(g, False, False, 0)

            self.cb_mode = self._make_combo(MODES, self.settings["mode"])
            self._grid_row(g, 0, "Execution Mode:", self.cb_mode)

            self.cb_lang = self._make_combo(LANGUAGES, self.settings["language"])
            self._grid_row(g, 1, "Voice Language:", self.cb_lang)

            self.sw_wake = Gtk.Switch()
            self.sw_wake.set_active(bool(self.settings["wake_word"]))
            self.sw_wake.set_halign(Gtk.Align.START)
            self._grid_row(g, 2, 'Require Wake Word ("Just Ask" / "Suno"):', self.sw_wake)

            self.sw_privacy = Gtk.Switch()
            self.sw_privacy.set_active(bool(self.settings["privacy_shield"]))
            self.sw_privacy.set_halign(Gtk.Align.START)
            self._grid_row(g, 3, "Universal PrivacyShield (Password & Vault Redaction):", self.sw_privacy)

            self.sw_confirm = Gtk.Switch()
            self.sw_confirm.set_active(bool(self.settings["require_confirmations"]))
            self.sw_confirm.set_halign(Gtk.Align.START)
            self._grid_row(g, 4, "Confirm Sensitive Actions (Send / Pay / Delete / Quit):", self.sw_confirm)

            btn_s = Gtk.Button(label="💾  Save Settings")
            btn_s.get_style_context().add_class("btn-primary")
            btn_s.connect("clicked", self.on_save_general_settings)
            c1.pack_start(btn_s, False, False, 0)
            page.pack_start(c1, False, False, 0)

            c2 = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            c2.get_style_context().add_class("card")
            t2 = Gtk.Label(label="System Diagnostics")
            t2.set_xalign(0)
            t2.get_style_context().add_class("card-title")
            c2.pack_start(t2, False, False, 0)

            brow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            for lbl, args in (
                ("🩺 Run Doctor", ["doctor"]),
                ("📋 Show Active Config", ["config"]),
            ):
                bt = Gtk.Button(label=lbl)
                bt.connect("clicked", lambda _b, a=args: self._run_cli_diag(a))
                brow.pack_start(bt, False, False, 0)
            c2.pack_start(brow, False, False, 0)

            sw = Gtk.ScrolledWindow()
            sw.set_min_content_height(220)
            self.diag_view = Gtk.TextView()
            self.diag_view.set_editable(False)
            self.diag_view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            self.diag_buf = self.diag_view.get_buffer()
            sw.add(self.diag_view)
            c2.pack_start(sw, True, True, 0)
            page.pack_start(c2, True, True, 0)
            return page

        # ---------- HELPERS ----------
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

        def _detect_os_driver(self) -> str:
            portal_bin = Path.home() / ".local" / "bin" / "just-ask-linux"
            wl = "Wayland" if os.environ.get("WAYLAND_DISPLAY") else "X11"
            if portal_bin.is_file():
                return f"✓ Native Portal Client ({wl})"
            return f"{wl} (run install-just-ask-linux.sh for PipeWire portal)"

        def _refresh_summary_cards(self) -> None:
            n = len(self.pool.enabled_models())
            if n > 0:
                self.lbl_pool_card.set_text(f"✓ {n} model(s) • {self.pool.strategy}")
            else:
                auto = discover_available_models(Config())
                if auto:
                    self.lbl_pool_card.set_text(f"Auto ({len(auto)} detected) • {self.pool.strategy}")
                else:
                    self.lbl_pool_card.set_text("0 models (Add in AI Models tab!)")
            self.lbl_cursor_card.set_text(
                f"{self.settings['cursor_color']} • {self.settings['cursor_style']} (non-blocking)"
            )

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
            self.settings["cursor_label"] = self.sw_label.get_active()
            self.settings["floating_hud"] = self.sw_hud.get_active()
            save_settings(self.settings)
            self._refresh_summary_cards()
            self.cursor_preview_area.queue_draw()

        def _animate_cursor_preview(self) -> bool:
            self._preview_phase += 0.04
            if self.notebook.get_current_page() == 2:
                self.cursor_preview_area.queue_draw()
            return True

        def _on_draw_cursor_preview(self, widget, cr) -> bool:
            alloc = widget.get_allocation()
            w, h = alloc.width, alloc.height
            cr.set_source_rgb(0.055, 0.075, 0.115)
            cr.rectangle(0, 0, w, h)
            cr.fill()
            rgb = hex_to_rgb01(self.settings["cursor_color"])
            draw_ai_cursor_cairo(
                cr,
                w * 0.25,
                h * 0.44,
                float(self.settings["cursor_size"]),
                rgb,
                self.settings["cursor_style"],
                alpha=1.0,
                pulse_phase=self._preview_phase,
                label="Clicking Search" if self.settings.get("cursor_label", True) else "",
            )
            return False

        def on_save_general_settings(self, *_args) -> None:
            self.settings["mode"] = self.cb_mode.get_active_id() or "drive"
            self.settings["language"] = self.cb_lang.get_active_id() or "auto"
            self.settings["wake_word"] = self.sw_wake.get_active()
            self.settings["privacy_shield"] = self.sw_privacy.get_active()
            self.settings["require_confirmations"] = self.sw_confirm.get_active()
            save_settings(self.settings)
            self._append_log("✓ Saved Voice & Safety settings.")

        def _append_log(self, line: str) -> None:
            ts = time.strftime("%H:%M:%S")
            end = self.log_buf.get_end_iter()
            self.log_buf.insert(end, f"[{ts}] {line}\n")
            mark = self.log_buf.create_mark(None, self.log_buf.get_end_iter(), False)
            self.log_view.scroll_to_mark(mark, 0.0, False, 0.0, 0.0)

        def _set_badge(self, text: str, cls: str = "") -> None:
            ctx = self.status_badge.get_style_context()
            for c in ("badge-ready", "badge-warn", "badge-err"):
                ctx.remove_class(c)
            if cls:
                ctx.add_class(cls)
            self.status_badge.set_text(text)

        def on_toggle_agent(self, *_args) -> None:
            if self.agent_running:
                self._stop_agent()
            else:
                self._start_agent()

        def _start_agent(self) -> None:
            cmd = [
                *self.cli_cmd,
                "serve",
                "--provider",
                f"multi:{self.pool.strategy}",
            ]
            try:
                self.agent_proc = subprocess.Popen(
                    cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1
                )
            except Exception as exc:
                self._append_log(f"⚠ Failed to start Just Ask agent: {exc}")
                return
            self.agent_running = True
            self.btn_voice.set_label("⏹  Stop Agent")
            self._set_badge(f"● RUNNING ({self.pool.strategy})", "badge-ready")
            emit_state("listening", f"Active ({self.pool.strategy})")
            self._append_log(f"Started Just Ask Multi-Model Brain ({self.pool.strategy})")
            threading.Thread(target=self._pump_proc_logs, daemon=True).start()

        def _pump_proc_logs(self) -> None:
            proc = self.agent_proc
            if not proc or not proc.stdout:
                return
            for line in proc.stdout:
                if line.strip():
                    GLib.idle_add(self._append_log, line.rstrip())
            GLib.idle_add(self._on_agent_exited)

        def _on_agent_exited(self) -> bool:
            self.agent_running = False
            self.agent_proc = None
            self.btn_voice.set_label("🎙  Start Agent")
            self._set_badge("● IDLE")
            emit_state("idle", "Stopped")
            return False

        def _stop_agent(self) -> None:
            if self.agent_proc is not None:
                try:
                    self.agent_proc.terminate()
                    self.agent_proc.wait(timeout=2)
                except Exception:
                    try:
                        self.agent_proc.kill()
                    except Exception:
                        pass
            self._on_agent_exited()

        def on_emergency_stop(self, *_args) -> None:
            self._stop_agent()
            emit_state("killed", "Stopped by user")
            self._set_badge("⛔ STOPPED", "badge-err")
            self._append_log("⛔ Emergency STOP triggered.")

        def on_run_command(self, *_args) -> None:
            text = self.cmd_entry.get_text().strip()
            if not text:
                return
            self.cmd_entry.set_text("")
            self._append_log(f"⚡ Running: \"{text}\" (via multi:{self.pool.strategy})")
            emit_cursor("action", -1, -1, text[:26])
            cmd = [
                *self.cli_cmd,
                "run",
                "--provider",
                f"multi:{self.pool.strategy}",
                "--live" if self.settings["mode"] != "dry-run" else "--dry-run",
                text,
            ]

            def worker():
                try:
                    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
                    for ln in proc.stdout.splitlines():
                        if ln.strip():
                            GLib.idle_add(self._append_log, "   " + ln)
                except Exception as exc:
                    GLib.idle_add(self._append_log, f"   ⚠ {exc}")

            threading.Thread(target=worker, daemon=True).start()

        def _run_cli_diag(self, cli_args: list[str]) -> None:
            self.diag_buf.set_text(f"Running `just-ask {' '.join(cli_args)}`...\n")

            def worker():
                try:
                    proc = subprocess.run([*self.cli_cmd, *cli_args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=30)
                    out = proc.stdout
                except Exception as exc:
                    out = f"Error: {exc}"
                GLib.idle_add(self.diag_buf.set_text, out)

            threading.Thread(target=worker, daemon=True).start()

        def on_close(self, *_args) -> None:
            self._stop_agent()
            self.overlay.shutdown()
            Gtk.main_quit()

    win = JustAskAppWindow()
    Gtk.main()


def main() -> None:
    run_gtk_app()


if __name__ == "__main__":
    main()
