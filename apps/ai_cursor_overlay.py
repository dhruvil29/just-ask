#!/usr/bin/env python3
"""Just Ask — Custom Colored AI Agent Cursor & Screen Overlay Engine (Wayland + X11 + Cross-OS).

Renders a distinct, glowing, user-customizable AI Mouse Pointer, animated glide trail,
click-ripple shockwaves, target bounding boxes, and a compact Floating HUD Pill whenever
Just Ask operates on your screen — 100% click-through so real input is never blocked!

Listens for ultra-low-latency fire-and-forget UDP JSON events on 127.0.0.1:8179.
Uses GTK3 + Cairo + GtkLayerShell (native Wayland full-screen overlay layer on COSMIC/Sway/wlroots)
with automatic X11 transparent overlay fallback.
"""

from __future__ import annotations

import json
import math
import os
import socket
import threading
import time
from collections import deque
from pathlib import Path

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
        cr.set_source_rgba(r, g, b, (0.14 if ring_idx == 0 else 0.28) * alpha)
        cr.arc(0, 0, s * 0.52 * radius_mult, 0, math.tau)
        cr.fill()

    if style == "crosshair":
        rad = s * 0.45
        cr.set_line_width(2.6)
        cr.set_source_rgba(r, g, b, 0.95 * alpha)
        cr.arc(0, 0, rad, 0, math.tau)
        cr.stroke()
        gap = rad * 0.42
        ext = rad * 1.45
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            cr.move_to(dx * gap, dy * gap)
            cr.line_to(dx * ext, dy * ext)
            cr.stroke()
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.95 * alpha)
        cr.arc(0, 0, 3.2, 0, math.tau)
        cr.fill()

    elif style == "dot_halo":
        cr.set_source_rgba(r, g, b, 0.35 * alpha)
        cr.arc(0, 0, s * (0.48 + 0.12 * pulse), 0, math.tau)
        cr.fill()
        cr.set_source_rgba(r, g, b, 0.95 * alpha)
        cr.arc(0, 0, s * 0.26, 0, math.tau)
        cr.fill()
        cr.set_line_width(2.5)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.95 * alpha)
        cr.arc(0, 0, s * 0.26, 0, math.tau)
        cr.stroke()

    else:
        # "arrow_ring" and "dual_badge": Distinct Glowing Colored AI Mouse Cursor Pointer!
        cr.set_line_width(2.0)
        cr.set_source_rgba(r, g, b, 0.85 * alpha)
        cr.arc(0, 0, s * (0.34 + 0.08 * pulse), 0, math.tau)
        cr.stroke()

        # Soft drop shadow
        cr.save()
        cr.translate(2.0, 3.0)
        _trace_pointer_path(cr, s)
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.45 * alpha)
        cr.fill()
        cr.restore()

        # Crisp colored AI cursor body + white contrast outline
        _trace_pointer_path(cr, s)
        cr.set_source_rgba(r, g, b, 0.98 * alpha)
        cr.fill_preserve()
        cr.set_line_width(2.2)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.96 * alpha)
        cr.stroke()

        # Tiny glowing "AI" pill anchored near cursor tail
        badge_x = s * 0.62
        badge_y = s * 0.72
        _draw_rounded_rect(cr, badge_x, badge_y, 26, 15, 7)
        cr.set_source_rgba(0.06, 0.08, 0.12, 0.92 * alpha)
        cr.fill_preserve()
        cr.set_line_width(1.3)
        cr.set_source_rgba(r, g, b, 0.95 * alpha)
        cr.stroke()
        cr.select_font_face("Sans", 0, 1)
        cr.set_font_size(9.5)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.98 * alpha)
        cr.move_to(badge_x + 6, badge_y + 11)
        cr.show_text("AI")

    # Action label bubble beside cursor
    if label:
        cr.select_font_face("Sans", 0, 1)
        cr.set_font_size(12.5)
        ext = cr.text_extents(label)
        pad_x = 11.0
        box_w = ext.width + pad_x * 2 + 12.0
        box_h = 26.0
        bx = s * 0.85
        by = -box_h * 0.5
        _draw_rounded_rect(cr, bx, by, box_w, box_h, 13.0)
        cr.set_source_rgba(0.07, 0.09, 0.14, 0.92 * alpha)
        cr.fill_preserve()
        cr.set_line_width(1.5)
        cr.set_source_rgba(r, g, b, 0.90 * alpha)
        cr.stroke()

        # Colored status dot inside action pill
        cr.set_source_rgba(r, g, b, alpha)
        cr.arc(bx + 11.0, by + box_h / 2.0, 4.0, 0, math.tau)
        cr.fill()

        cr.set_source_rgba(0.96, 0.98, 1.0, 0.98 * alpha)
        cr.move_to(bx + 20.0, by + 17.0)
        cr.show_text(label)

    cr.restore()


def _trace_pointer_path(cr, s: float) -> None:
    cr.move_to(0.0, 0.0)
    cr.line_to(0.0, s * 0.96)
    cr.line_to(s * 0.25, s * 0.72)
    cr.line_to(s * 0.44, s * 1.06)
    cr.line_to(s * 0.58, s * 0.99)
    cr.line_to(s * 0.40, s * 0.66)
    cr.line_to(s * 0.74, s * 0.64)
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
    """Full-screen 60 FPS transparent click-through Cairo overlay (Wayland LayerShell + X11)."""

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

        is_wayland = bool(os.environ.get("WAYLAND_DISPLAY"))
        # On Wayland use TOPLEVEL + GtkLayerShell (Layer.OVERLAY); on X11 use POPUP so
        # the colored AI cursor ALWAYS floats above every window without stealing focus!
        win_type = Gtk.WindowType.TOPLEVEL if is_wayland else Gtk.WindowType.POPUP
        self.win = Gtk.Window(type=win_type)
        self.win.set_title("Just Ask AI Cursor Overlay")
        self.win.set_decorated(False)
        self.win.set_skip_taskbar_hint(True)
        self.win.set_skip_pager_hint(True)
        self.win.set_accept_focus(False)
        self.win.set_focus_on_map(False)
        self.win.set_app_paintable(True)

        screen = self.win.get_screen()
        visual = screen.get_rgba_visual()
        if visual is not None:
            self.win.set_visual(visual)

        # Try native Wayland GtkLayerShell first (Pop!_OS COSMIC / Sway / Hyprland / wlroots)
        if is_wayland:
            try:
                gi.require_version("GtkLayerShell", "0.1")
                from gi.repository import GtkLayerShell

                if GtkLayerShell.is_supported():
                    GtkLayerShell.init_for_window(self.win)
                    GtkLayerShell.set_layer(self.win, GtkLayerShell.Layer.OVERLAY)
                    GtkLayerShell.set_keyboard_mode(self.win, GtkLayerShell.KeyboardMode.NONE)
                    GtkLayerShell.set_exclusive_zone(self.win, -1)
                    for edge in (
                        GtkLayerShell.Edge.TOP,
                        GtkLayerShell.Edge.BOTTOM,
                        GtkLayerShell.Edge.LEFT,
                        GtkLayerShell.Edge.RIGHT,
                    ):
                        GtkLayerShell.set_anchor(self.win, edge, True)
                    self.wayland_layer_shell = True
            except Exception:
                self.wayland_layer_shell = False

        # Determine primary monitor geometry
        display = Gdk.Display.get_default()
        mon = display.get_primary_monitor() if display else None
        if mon is None and display and display.get_n_monitors() > 0:
            mon = display.get_monitor(0)
        if mon is not None:
            geo = mon.get_geometry()
            self.screen_w, self.screen_h = geo.width, geo.height
        else:
            self.screen_w, self.screen_h = 1920, 1080

        if not self.wayland_layer_shell:
            self.win.set_keep_above(True)
            self.win.set_default_size(self.screen_w, self.screen_h)
            self.win.move(0, 0)
            self.win.stick()

        self.area = Gtk.DrawingArea()
        self.area.connect("draw", self._on_draw)
        self.win.add(self.area)
        self.win.connect("realize", self._make_click_through)
        self.win.connect("size-allocate", self._make_click_through)

        # Animation state
        self.cur_x = self.screen_w * 0.5
        self.cur_y = self.screen_h * 0.5
        self.target_x = self.cur_x
        self.target_y = self.cur_y
        self.cursor_last_active = 0.0
        self.cursor_label = ""
        self.target_rect = None  # (cx, cy, w, h, expire_t)
        self.ripples: list[dict] = []
        self.trail: deque[tuple[float, float, float]] = deque(maxlen=22)

        self.hud_state = "idle"
        self.hud_detail = "Ready"
        self.hud_updated_at = 0.0
        self._start_t = time.monotonic()

        self._stop_evt = threading.Event()
        self._udp_thread = threading.Thread(target=self._udp_listener, daemon=True)
        self._udp_thread.start()

        self.win.show_all()
        self._make_click_through()
        self.GLib.timeout_add(16, self._tick)  # ~60 FPS smooth animation

    def _make_click_through(self, *_args) -> None:
        """Sets an empty Cairo input region so EVERY mouse click passes straight through to apps below."""
        try:
            empty_region = self.cairo.Region()
            self.win.input_shape_combine_region(empty_region)
            gdk_win = self.win.get_window()
            if gdk_win is not None:
                gdk_win.set_pass_through(True)
        except Exception:
            pass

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
        etype = msg.get("type", "cursor")
        if etype == "state":
            self.hud_state = msg.get("state", "idle")
            self.hud_detail = msg.get("detail", "")
            self.hud_updated_at = now
            return False

        # Cursor event
        x = int(msg.get("x", -1))
        y = int(msg.get("y", -1))
        w = int(msg.get("w", 0))
        h = int(msg.get("h", 0))
        kind = msg.get("kind", "click")
        label = msg.get("label", "")

        if x < 0 or y < 0:
            # Anchor non-coordinate actions (scroll/open/hotkey) cleanly near top-center below HUD
            x = int(self.screen_w * 0.5)
            y = int(min(130, self.screen_h * 0.14))

        self.target_x = float(max(8, min(self.screen_w - 8, x)))
        self.target_y = float(max(8, min(self.screen_h - 8, y)))
        self.cursor_last_active = now
        self.cursor_label = label
        self.hud_state = "acting"
        self.hud_detail = label or kind
        self.hud_updated_at = now

        if w > 4 and h > 4:
            self.target_rect = (self.target_x, self.target_y, float(w), float(h), now + 2.2)

        if kind in ("click", "type", "guide", "scroll", "action"):
            self.ripples.append({
                "x": self.target_x,
                "y": self.target_y,
                "start": now,
                "duration": 0.72 if kind != "guide" else 1.6,
                "max_r": 58.0 if kind != "guide" else 84.0,
            })
        return False

    def run_demo_preview(self) -> None:
        """Runs a live 3-point colored AI cursor demonstration across the screen!"""
        cx, cy = int(self.screen_w * 0.5), int(self.screen_h * 0.45)
        steps = [
            (0, {"type": "cursor", "kind": "move", "x": cx - 220, "y": cy - 80, "w": 0, "h": 0, "label": "AI Cursor Active"}),
            (450, {"type": "cursor", "kind": "click", "x": cx + 190, "y": cy - 40, "w": 150, "h": 44, "label": "Clicking Search"}),
            (1050, {"type": "cursor", "kind": "type", "x": cx, "y": cy + 110, "w": 240, "h": 40, "label": "Typing Command"}),
            (1650, {"type": "cursor", "kind": "guide", "x": cx - 120, "y": cy + 40, "w": 120, "h": 46, "label": "Guide Spotlight"}),
        ]
        for delay_ms, ev in steps:
            self.GLib.timeout_add(delay_ms, lambda e=ev: self.handle_event(e))

    def _tick(self) -> bool:
        if self._stop_evt.is_set():
            return False
        now = time.monotonic()
        # Smooth cubic-like glide interpolation toward target
        dx = self.target_x - self.cur_x
        dy = self.target_y - self.cur_y
        if abs(dx) > 0.4 or abs(dy) > 0.4:
            self.cur_x += dx * 0.24
            self.cur_y += dy * 0.24
            self.trail.append((self.cur_x, self.cur_y, now))

        self.ripples = [rp for rp in self.ripples if now - rp["start"] < rp["duration"]]
        if self.target_rect and now > self.target_rect[4]:
            self.target_rect = None

        # Only redraw when something is visible (0% CPU when idle!)
        cfg = self.get_settings()
        active_cursor = (now - self.cursor_last_active) < 3.4
        show_hud = cfg.get("floating_hud", True) and (
            self.hud_state in ("listening", "transcribing", "thinking", "acting", "killed", "needs_ai")
            or (now - self.hud_updated_at) < 3.5
        )
        if active_cursor or self.ripples or show_hud:
            self.area.queue_draw()
        return True

    def _on_draw(self, _widget, cr) -> bool:
        # Clear completely transparent
        cr.set_operator(self.cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(self.cairo.OPERATOR_OVER)

        cfg = self.get_settings()
        now = time.monotonic()
        rgb = hex_to_rgb01(cfg.get("cursor_color", "#00E5FF"))
        r, g, b = rgb

        # 1. Floating Top-Center Mini-HUD Pill
        if cfg.get("floating_hud", True):
            hud_active = self.hud_state in ("listening", "transcribing", "thinking", "acting", "killed", "needs_ai")
            hud_fade = 1.0 if hud_active else max(0.0, 1.0 - (now - self.hud_updated_at) / 3.5)
            if hud_fade > 0.02:
                self._draw_hud_pill(cr, rgb, hud_fade, now - self._start_t)

        if not cfg.get("cursor_overlay_enabled", True):
            return False

        # 2. Target UI Element Spotlight Bounding Box
        if self.target_rect:
            cx, cy, rw, rh, exp = self.target_rect
            rem = max(0.0, min(1.0, (exp - now) / 0.6))
            _draw_rounded_rect(cr, cx - rw / 2.0 - 4, cy - rh / 2.0 - 4, rw + 8, rh + 8, 8.0)
            cr.set_source_rgba(r, g, b, 0.14 * rem)
            cr.fill_preserve()
            cr.set_line_width(2.2)
            cr.set_source_rgba(r, g, b, 0.90 * rem)
            cr.stroke()

        # 3. Click Ripples
        if cfg.get("cursor_ripple", True):
            for rp in self.ripples:
                t = (now - rp["start"]) / rp["duration"]
                if 0.0 <= t <= 1.0:
                    ease = 1.0 - (1.0 - t) ** 3
                    rad = 8.0 + rp["max_r"] * ease
                    fade = (1.0 - t) ** 1.5
                    cr.set_line_width(3.0 * fade + 0.8)
                    cr.set_source_rgba(r, g, b, 0.88 * fade)
                    cr.arc(rp["x"], rp["y"], rad, 0, math.tau)
                    cr.stroke()
                    cr.set_line_width(1.6 * fade + 0.4)
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.55 * fade)
                    cr.arc(rp["x"], rp["y"], rad * 0.62, 0, math.tau)
                    cr.stroke()

        # 4. Smooth Neon Glide Trail
        age = now - self.cursor_last_active
        if age < 3.4:
            alpha = 1.0 if age < 2.6 else max(0.0, 1.0 - (age - 2.6) / 0.8)
            if cfg.get("cursor_trail", True) and len(self.trail) >= 2:
                pts = [(tx, ty, ts) for tx, ty, ts in self.trail if now - ts < 0.45]
                for idx in range(1, len(pts)):
                    p0, p1 = pts[idx - 1], pts[idx]
                    seg_a = max(0.0, 1.0 - (now - p1[2]) / 0.45) * 0.55 * alpha
                    cr.set_line_width(3.8 * (idx / len(pts)))
                    cr.set_source_rgba(r, g, b, seg_a)
                    cr.move_to(p0[0], p0[1])
                    cr.line_to(p1[0], p1[1])
                    cr.stroke()

            # 5. Glowing Custom-Colored AI Cursor!
            lbl = self.cursor_label if cfg.get("cursor_label", True) else ""
            draw_ai_cursor_cairo(
                cr,
                self.cur_x,
                self.cur_y,
                float(cfg.get("cursor_size", 34)),
                rgb,
                cfg.get("cursor_style", "arrow_ring"),
                alpha=alpha,
                pulse_phase=now - self._start_t,
                label=lbl,
            )
        return False

    def _draw_hud_pill(self, cr, rgb: tuple[float, float, float], alpha: float, elapsed: float) -> None:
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
        if len(text) > 54:
            text = text[:51] + "..."

        cr.select_font_face("Sans", 0, 1)
        cr.set_font_size(13.0)
        ext = cr.text_extents(text)
        pill_w = ext.width + 46.0
        pill_h = 34.0
        px = (self.screen_w - pill_w) * 0.5
        py = 14.0

        _draw_rounded_rect(cr, px, py, pill_w, pill_h, 17.0)
        cr.set_source_rgba(0.06, 0.08, 0.13, 0.90 * alpha)
        cr.fill_preserve()
        cr.set_line_width(1.6)
        cr.set_source_rgba(dr, dg, db, 0.85 * alpha)
        cr.stroke()

        pulse = 0.65 + 0.35 * math.sin(elapsed * 6.0)
        cr.set_source_rgba(dr, dg, db, 0.30 * alpha * pulse)
        cr.arc(px + 18.0, py + pill_h * 0.5, 8.5, 0, math.tau)
        cr.fill()
        cr.set_source_rgba(dr, dg, db, 0.98 * alpha)
        cr.arc(px + 18.0, py + pill_h * 0.5, 4.6, 0, math.tau)
        cr.fill()

        cr.set_source_rgba(0.95, 0.97, 1.0, 0.98 * alpha)
        cr.move_to(px + 32.0, py + 21.5)
        cr.show_text(text)

    def shutdown(self) -> None:
        self._stop_evt.set()
        try:
            self.win.destroy()
        except Exception:
            pass
