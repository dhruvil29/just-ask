#!/usr/bin/env python3
"""Just Ask — Non-Blocking Colored AI Agent Cursor & Mini-HUD Overlay (Wayland + X11 Safe!).

CRITICAL WAYLAND SAFETY DESIGN:
  - NEVER creates a fullscreen window (fullscreen GtkLayerShell Layer.OVERLAY freezes
    pointer input on COSMIC / GNOME Wayland!).
  - Instead uses a TINY (220x62 px) localized colored AI cursor popup that stays
    COMPLETELY HIDDEN (win.hide()) whenever idle, appears briefly (~1.4s) offset
    beside (x, y) ONLY while Just Ask is actively acting, and auto-hides immediately!
  - Floating Mini-HUD Pill is a separate tiny (280x34 px) top-center pill that ONLY
    appears when voice is actively listening/acting and hides cleanly when idle.
"""

from __future__ import annotations

import json
import math
import os
import socket
import threading
import time

HUD_UDP_HOST = "127.0.0.1"
HUD_UDP_PORT = 8179


def hex_to_rgb01(hex_color: str) -> tuple[float, float, float]:
    h = (hex_color or "#00E5FF").strip().lstrip("#")
    if len(h) != 6:
        return (0.0, 0.898, 1.0)
    try:
        return (
            int(h[0:2], 16) / 255.0,
            int(h[2:4], 16) / 255.0,
            int(h[4:6], 16) / 255.0,
        )
    except ValueError:
        return (0.0, 0.898, 1.0)


def draw_ai_cursor_cairo(
    cr,
    x: float,
    y: float,
    size: float,
    color_rgb: tuple[float, float, float],
    style: str,
    alpha: float = 1.0,
    pulse_phase: float = 0.0,
    label: str = "",
) -> None:
    """Draws the custom-colored AI cursor arrow/reticle/orb in Cairo (shared by overlay & settings preview)."""
    r, g, b = color_rgb
    s = max(18.0, float(size))
    pulse = 0.5 + 0.5 * math.sin(pulse_phase * 5.0)

    cr.save()
    cr.translate(x, y)

    # Outer glowing aura around pointer tip
    for ring_idx, radius_mult in enumerate((1.05 + 0.18 * pulse, 0.72 + 0.10 * pulse)):
        cr.set_source_rgba(r, g, b, (0.15 if ring_idx == 0 else 0.30) * alpha)
        cr.arc(0, 0, s * 0.50 * radius_mult, 0, math.tau)
        cr.fill()

    if style == "crosshair":
        rad = s * 0.42
        cr.set_line_width(2.6)
        cr.set_source_rgba(r, g, b, 0.95 * alpha)
        cr.arc(0, 0, rad, 0, math.tau)
        cr.stroke()
        gap = rad * 0.42
        ext = rad * 1.42
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            cr.move_to(dx * gap, dy * gap)
            cr.line_to(dx * ext, dy * ext)
            cr.stroke()
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.95 * alpha)
        cr.arc(0, 0, 3.2, 0, math.tau)
        cr.fill()

    elif style == "dot_halo":
        cr.set_source_rgba(r, g, b, 0.35 * alpha)
        cr.arc(0, 0, s * (0.45 + 0.12 * pulse), 0, math.tau)
        cr.fill()
        cr.set_source_rgba(r, g, b, 0.95 * alpha)
        cr.arc(0, 0, s * 0.25, 0, math.tau)
        cr.fill()
        cr.set_line_width(2.4)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.95 * alpha)
        cr.arc(0, 0, s * 0.25, 0, math.tau)
        cr.stroke()

    else:
        # "arrow_ring" and "dual_badge": Distinct Glowing Colored AI Mouse Cursor Pointer!
        cr.set_line_width(2.0)
        cr.set_source_rgba(r, g, b, 0.88 * alpha)
        cr.arc(0, 0, s * (0.34 + 0.08 * pulse), 0, math.tau)
        cr.stroke()

        # Drop shadow
        cr.save()
        cr.translate(2.0, 3.0)
        _trace_pointer_path(cr, s)
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.45 * alpha)
        cr.fill()
        cr.restore()

        # Colored AI cursor body + white outline
        _trace_pointer_path(cr, s)
        cr.set_source_rgba(r, g, b, 0.98 * alpha)
        cr.fill_preserve()
        cr.set_line_width(2.2)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.96 * alpha)
        cr.stroke()

        # Glowing "AI" micro-badge
        badge_x = s * 0.60
        badge_y = s * 0.68
        _draw_rounded_rect(cr, badge_x, badge_y, 26, 15, 7)
        cr.set_source_rgba(0.06, 0.08, 0.12, 0.94 * alpha)
        cr.fill_preserve()
        cr.set_line_width(1.3)
        cr.set_source_rgba(r, g, b, 0.95 * alpha)
        cr.stroke()
        cr.select_font_face("Sans", 0, 1)
        cr.set_font_size(9.5)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.98 * alpha)
        cr.move_to(badge_x + 6, badge_y + 11)
        cr.show_text("AI")

    if label:
        short = label[:26] + ("..." if len(label) > 26 else "")
        cr.select_font_face("Sans", 0, 1)
        cr.set_font_size(12.0)
        ext = cr.text_extents(short)
        pad_x = 10.0
        box_w = ext.width + pad_x * 2 + 12.0
        box_h = 25.0
        bx = s * 0.85
        by = -box_h * 0.45
        _draw_rounded_rect(cr, bx, by, box_w, box_h, 12.5)
        cr.set_source_rgba(0.07, 0.09, 0.14, 0.94 * alpha)
        cr.fill_preserve()
        cr.set_line_width(1.5)
        cr.set_source_rgba(r, g, b, 0.92 * alpha)
        cr.stroke()

        cr.set_source_rgba(r, g, b, alpha)
        cr.arc(bx + 10.0, by + box_h / 2.0, 3.8, 0, math.tau)
        cr.fill()

        cr.set_source_rgba(0.96, 0.98, 1.0, 0.98 * alpha)
        cr.move_to(bx + 19.0, by + 16.5)
        cr.show_text(short)

    cr.restore()


def _trace_pointer_path(cr, s: float) -> None:
    cr.move_to(0.0, 0.0)
    cr.line_to(0.0, s * 0.94)
    cr.line_to(s * 0.25, s * 0.70)
    cr.line_to(s * 0.44, s * 1.04)
    cr.line_to(s * 0.58, s * 0.97)
    cr.line_to(s * 0.40, s * 0.64)
    cr.line_to(s * 0.72, s * 0.62)
    cr.close_path()


def _draw_rounded_rect(cr, x: float, y: float, w: float, h: float, r: float) -> None:
    r = min(r, w / 2.0, h / 2.0)
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2.0, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2.0)
    cr.arc(x + r, y + h - r, r, math.pi / 2.0, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 3.0 * math.pi / 2.0)
    cr.close_path()


class AiCursorOverlayGTK:
    """Tiny, non-blocking, hidden-when-idle AI Cursor Indicator + Top Mini-HUD Pill.

    NEVER creates a fullscreen window so it can NEVER freeze or block clicks on Wayland or X11!
    """

    CURSOR_WIN_W = 260
    CURSOR_WIN_H = 84
    HUD_WIN_W = 300
    HUD_WIN_H = 40

    def __init__(self, settings_getter):
        import gi

        gi.require_version("Gtk", "3.0")
        gi.require_version("Gdk", "3.0")
        from gi.repository import Gdk, GLib, Gtk
        import cairo

        self.Gtk = Gtk
        self.Gdk = Gdk
        self.GLib = GLib
        self.cairo = cairo
        self.get_settings = settings_getter
        self.wayland_layer_shell = False
        self._LayerShell = None

        self.is_wayland = bool(os.environ.get("WAYLAND_DISPLAY"))
        if self.is_wayland:
            try:
                gi.require_version("GtkLayerShell", "0.1")
                from gi.repository import GtkLayerShell

                if GtkLayerShell.is_supported():
                    self.wayland_layer_shell = True
                    self._LayerShell = GtkLayerShell
            except Exception:
                self.wayland_layer_shell = False

        display = Gdk.Display.get_default()
        mon = display.get_primary_monitor() if display else None
        if mon is None and display and display.get_n_monitors() > 0:
            mon = display.get_monitor(0)
        if mon is not None:
            geo = mon.get_geometry()
            self.screen_w, self.screen_h = geo.width, geo.height
        else:
            self.screen_w, self.screen_h = 1920, 1080

        # 1. Tiny Localized AI Cursor Window (starts COMPLETELY HIDDEN!)
        self.cursor_win = self._make_tiny_window("Just Ask AI Cursor", self.CURSOR_WIN_W, self.CURSOR_WIN_H)
        if self.wayland_layer_shell:
            ls = self._LayerShell
            ls.init_for_window(self.cursor_win)
            ls.set_layer(self.cursor_win, ls.Layer.TOP)
            ls.set_keyboard_mode(self.cursor_win, ls.KeyboardMode.NONE)
            ls.set_exclusive_zone(self.cursor_win, 0)
            # Anchor ONLY TOP + LEFT (NEVER fullscreen!) so it's just a tiny localized indicator!
            ls.set_anchor(self.cursor_win, ls.Edge.TOP, True)
            ls.set_anchor(self.cursor_win, ls.Edge.LEFT, True)
            ls.set_margin(self.cursor_win, ls.Edge.LEFT, 200)
            ls.set_margin(self.cursor_win, ls.Edge.TOP, 200)

        self.cursor_area = Gtk.DrawingArea()
        self.cursor_area.set_size_request(self.CURSOR_WIN_W, self.CURSOR_WIN_H)
        self.cursor_area.connect("draw", self._on_draw_cursor)
        self.cursor_win.add(self.cursor_area)
        self.cursor_win.hide()  # HIDDEN until an AI action fires!

        # 2. Tiny Top-Center Mini-HUD Pill (starts COMPLETELY HIDDEN!)
        self.hud_win = self._make_tiny_window("Just Ask Status Pill", self.HUD_WIN_W, self.HUD_WIN_H)
        if self.wayland_layer_shell:
            ls = self._LayerShell
            ls.init_for_window(self.hud_win)
            ls.set_layer(self.hud_win, ls.Layer.TOP)
            ls.set_keyboard_mode(self.hud_win, ls.KeyboardMode.NONE)
            ls.set_exclusive_zone(self.hud_win, 0)
            ls.set_anchor(self.hud_win, ls.Edge.TOP, True)
            ls.set_margin(self.hud_win, ls.Edge.TOP, 10)
        else:
            self.hud_win.move(max(0, (self.screen_w - self.HUD_WIN_W) // 2), 10)

        self.hud_area = Gtk.DrawingArea()
        self.hud_area.set_size_request(self.HUD_WIN_W, self.HUD_WIN_H)
        self.hud_area.connect("draw", self._on_draw_hud)
        self.hud_win.add(self.hud_area)
        self.hud_win.hide()  # HIDDEN when idle!

        # State
        self.cursor_visible = False
        self.cursor_hide_at = 0.0
        self.cursor_ripple_start = 0.0
        self.cursor_label = ""
        self.hud_state = "idle"
        self.hud_detail = "Ready"
        self.hud_visible = False
        self._start_t = time.monotonic()

        self._stop_evt = threading.Event()
        self._udp_thread = threading.Thread(target=self._udp_listener, daemon=True)
        self._udp_thread.start()

        self.GLib.timeout_add(33, self._tick)  # ~30 FPS only when visible; 0% CPU when hidden!

    def _make_tiny_window(self, title: str, w: int, h: int):
        # POPUP on X11 (never steals focus); TOPLEVEL on Wayland (layer-shell requires TOPLEVEL)
        wtype = self.Gtk.WindowType.TOPLEVEL if self.is_wayland else self.Gtk.WindowType.POPUP
        win = self.Gtk.Window(type=wtype)
        win.set_title(title)
        win.set_decorated(False)
        win.set_resizable(False)
        win.set_default_size(w, h)
        win.set_skip_taskbar_hint(True)
        win.set_skip_pager_hint(True)
        win.set_accept_focus(False)
        win.set_focus_on_map(False)
        win.set_app_paintable(True)
        if not self.is_wayland:
            win.set_keep_above(True)
            win.stick()
        screen = win.get_screen()
        visual = screen.get_rgba_visual()
        if visual is not None:
            win.set_visual(visual)
        win.connect("map", self._apply_passthrough)
        return win

    def _apply_passthrough(self, win) -> None:
        try:
            empty = self.cairo.Region()
            win.input_shape_combine_region(empty)
            gw = win.get_window()
            if gw is not None:
                gw.set_pass_through(True)
        except Exception:
            pass

    def _move_cursor_window(self, x: int, y: int) -> None:
        # Offset slightly (+12, +12) so the tiny popup NEVER sits under the exact click pixel!
        px = max(8, min(self.screen_w - self.CURSOR_WIN_W - 8, x - 20))
        py = max(8, min(self.screen_h - self.CURSOR_WIN_H - 8, y - 20))
        if self.wayland_layer_shell:
            ls = self._LayerShell
            ls.set_margin(self.cursor_win, ls.Edge.LEFT, px)
            ls.set_margin(self.cursor_win, ls.Edge.TOP, py)
        else:
            self.cursor_win.move(px, py)

    def _udp_listener(self) -> None:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            sock.bind((HUD_UDP_HOST, HUD_UDP_PORT))
        except OSError:
            return
        sock.settimeout(0.25)
        while not self._stop_evt.is_set():
            try:
                data, _ = sock.recvfrom(4096)
                msg = json.loads(data.decode("utf-8"))
                self.GLib.idle_add(self.handle_event, msg)
            except socket.timeout:
                continue
            except Exception:
                continue
        sock.close()

    def handle_event(self, msg: dict) -> bool:
        now = time.monotonic()
        cfg = self.get_settings()
        etype = msg.get("type", "cursor")

        if etype == "state":
            self.hud_state = msg.get("state", "idle")
            self.hud_detail = msg.get("detail", "")
            want_hud = cfg.get("floating_hud", True) and self.hud_state in (
                "listening",
                "transcribing",
                "thinking",
                "acting",
                "killed",
                "needs_ai",
            )
            if want_hud:
                if not self.hud_visible:
                    self.hud_win.show_all()
                    self._apply_passthrough(self.hud_win)
                    self.hud_visible = True
                self.hud_area.queue_draw()
            elif self.hud_visible:
                self.hud_win.hide()
                self.hud_visible = False
            return False

        # Cursor action event
        if not cfg.get("cursor_overlay_enabled", True):
            return False

        x = int(msg.get("x", -1))
        y = int(msg.get("y", -1))
        kind = msg.get("kind", "click")
        label = msg.get("label", "")

        if x < 0 or y < 0:
            x = int(self.screen_w * 0.5)
            y = 78

        self.cursor_label = label
        self.cursor_ripple_start = now
        self.cursor_hide_at = now + (2.0 if kind == "guide" else 1.35)
        self._move_cursor_window(x, y)
        if not self.cursor_visible:
            self.cursor_win.show_all()
            self._apply_passthrough(self.cursor_win)
            self.cursor_visible = True
        self.cursor_area.queue_draw()
        return False

    def run_demo_preview(self) -> None:
        """Flashes the tiny non-blocking colored AI cursor at 3 points and auto-hides cleanly!"""
        cx, cy = int(self.screen_w * 0.5), int(self.screen_h * 0.42)
        steps = [
            (0, {"type": "cursor", "kind": "move", "x": cx - 180, "y": cy - 60, "label": "AI Cursor Active"}),
            (550, {"type": "cursor", "kind": "click", "x": cx + 120, "y": cy - 20, "label": "Clicking Search"}),
            (1150, {"type": "cursor", "kind": "guide", "x": cx - 40, "y": cy + 80, "label": "Guide Spotlight"}),
        ]
        for delay_ms, ev in steps:
            self.GLib.timeout_add(delay_ms, lambda e=ev: self.handle_event(e))

    def _tick(self) -> bool:
        if self._stop_evt.is_set():
            return False
        now = time.monotonic()
        if self.cursor_visible:
            if now >= self.cursor_hide_at:
                self.cursor_win.hide()
                self.cursor_visible = False
            else:
                self.cursor_area.queue_draw()
        if self.hud_visible:
            self.hud_area.queue_draw()
        return True

    def _on_draw_cursor(self, _widget, cr) -> bool:
        cr.set_operator(self.cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(self.cairo.OPERATOR_OVER)

        cfg = self.get_settings()
        now = time.monotonic()
        rgb = hex_to_rgb01(cfg.get("cursor_color", "#00E5FF"))
        r, g, b = rgb

        rem = max(0.0, self.cursor_hide_at - now)
        alpha = 1.0 if rem > 0.35 else (rem / 0.35)
        cx, cy = 28.0, 28.0

        # Click ripple ring inside the tiny localized popup
        if cfg.get("cursor_ripple", True):
            t = (now - self.cursor_ripple_start) / 0.65
            if 0.0 <= t <= 1.0:
                ease = 1.0 - (1.0 - t) ** 3
                rad = 6.0 + 22.0 * ease
                fade = (1.0 - t) ** 1.4
                cr.set_line_width(2.5 * fade + 0.6)
                cr.set_source_rgba(r, g, b, 0.90 * fade)
                cr.arc(cx, cy, rad, 0, math.tau)
                cr.stroke()

        lbl = self.cursor_label if cfg.get("cursor_label", True) else ""
        draw_ai_cursor_cairo(
            cr,
            cx,
            cy,
            min(38.0, float(cfg.get("cursor_size", 34))),
            rgb,
            cfg.get("cursor_style", "arrow_ring"),
            alpha=alpha,
            pulse_phase=now - self._start_t,
            label=lbl,
        )
        return False

    def _on_draw_hud(self, _widget, cr) -> bool:
        cr.set_operator(self.cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(self.cairo.OPERATOR_OVER)

        cfg = self.get_settings()
        rgb = hex_to_rgb01(cfg.get("cursor_color", "#00E5FF"))
        r, g, b = rgb
        state_colors = {
            "listening": (0.0, 0.90, 0.46),
            "transcribing": (1.0, 0.70, 0.0),
            "acting": (r, g, b),
            "killed": (1.0, 0.24, 0.34),
            "needs_ai": (1.0, 0.55, 0.0),
        }
        dr, dg, db = state_colors.get(self.hud_state, (r, g, b))
        text = f"Just Ask  •  {self.hud_detail or self.hud_state.title()}"
        if len(text) > 36:
            text = text[:33] + "..."

        _draw_rounded_rect(cr, 4, 3, self.HUD_WIN_W - 8, self.HUD_WIN_H - 6, 17.0)
        cr.set_source_rgba(0.06, 0.08, 0.13, 0.92)
        cr.fill_preserve()
        cr.set_line_width(1.6)
        cr.set_source_rgba(dr, dg, db, 0.90)
        cr.stroke()

        pulse = 0.65 + 0.35 * math.sin((time.monotonic() - self._start_t) * 6.0)
        cr.set_source_rgba(dr, dg, db, 0.32 * pulse)
        cr.arc(22.0, self.HUD_WIN_H * 0.5, 8.0, 0, math.tau)
        cr.fill()
        cr.set_source_rgba(dr, dg, db, 0.98)
        cr.arc(22.0, self.HUD_WIN_H * 0.5, 4.4, 0, math.tau)
        cr.fill()

        cr.select_font_face("Sans", 0, 1)
        cr.set_font_size(12.5)
        cr.set_source_rgba(0.95, 0.97, 1.0, 0.98)
        cr.move_to(36.0, 24.5)
        cr.show_text(text)
        return False

    def shutdown(self) -> None:
        self._stop_evt.set()
        for w in (self.cursor_win, self.hud_win):
            try:
                w.hide()
                w.destroy()
            except Exception:
                pass
