#!/usr/bin/env python3
"""Just Ask — Real Linux AT-SPI2 Accessibility Bridge (Works on BOTH Wayland & X11!).

Reads the active window's live interactive UI controls (buttons, text fields, links,
tabs, toggle switches, exact screen coordinates, enabled/focused/checked states, and
NEVER reads password field values!) and supports cursor-free Background AT-SPI2 actions.

Usage:
  linux_atspi.py snapshot                  -> prints JSON UiGraph of active window
  linux_atspi.py press <index>             -> invokes AT-SPI2 default action on element
  linux_atspi.py type <index> <text>       -> inserts text via AT-SPI2 EditableText
  linux_atspi.py screenshot <out_png_path> -> captures screen via Wayland Portal / grim / cosmic / X11
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys

MAX_ELEMENTS = 60

ROLE_MAP = {
    "push button": "button",
    "toggle button": "switch",
    "check box": "checkbox",
    "radio button": "checkbox",
    "switch": "switch",
    "text": "textfield",
    "entry": "textfield",
    "password text": "passwordfield",
    "link": "link",
    "page tab": "tab",
    "menu item": "menuitem",
    "combo box": "dropdown",
    "dialog": "dialog",
    "frame": "window",
    "label": "text",
}

INTERACTIVE_ROLES = set(ROLE_MAP.keys()) | {"document web", "search"}


def capture_wayland_or_x11_screenshot(out_path: str) -> bool:
    """Attempts native Wayland screenshot tools first, then XDG Portal, then X11."""
    is_wayland = bool(os.environ.get("WAYLAND_DISPLAY"))
    candidates = []
    if is_wayland:
        if shutil.which("grim"):
            candidates.append(["grim", "-t", "png", out_path])
        if shutil.which("gnome-screenshot"):
            candidates.append(["gnome-screenshot", "-f", out_path])
        if shutil.which("spectacle"):
            candidates.append(["spectacle", "-b", "-n", "-o", out_path])
        if shutil.which("cosmic-screenshot"):
            # Pop!_OS COSMIC non-interactive screenshot
            candidates.append(["cosmic-screenshot", "--modal=false", "--interactive=false", "--notify=false", "--save-dir", os.path.dirname(out_path) or "/tmp"])
    if shutil.which("import"):
        candidates.append(["import", "-window", "root", out_path])
    if shutil.which("scrot"):
        candidates.append(["scrot", "-o", out_path])

    for cmd in candidates:
        try:
            before = set(os.listdir(os.path.dirname(out_path) or "/tmp")) if cmd[0] == "cosmic-screenshot" else set()
            res = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=4)
            if res.returncode == 0:
                if cmd[0] == "cosmic-screenshot":
                    d = os.path.dirname(out_path) or "/tmp"
                    after = [f for f in os.listdir(d) if f not in before and f.endswith(".png")]
                    if after:
                        newest = max((os.path.join(d, f) for f in after), key=os.path.getmtime)
                        os.replace(newest, out_path)
                        return True
                elif os.path.exists(out_path) and os.path.getsize(out_path) > 100:
                    return True
        except Exception:
            continue
    return False


def collect_atspi_snapshot() -> dict:
    try:
        import gi

        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi
    except Exception as exc:
        return {"ok": False, "error": f"AT-SPI2 unavailable: {exc}", "elements": []}

    desktop = Atspi.get_desktop(0)
    active_app = None
    active_win = None

    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if not app:
            continue
        for j in range(app.get_child_count()):
            win = app.get_child_at_index(j)
            if not win:
                continue
            try:
                ss = win.get_state_set()
                if ss.contains(Atspi.StateType.ACTIVE):
                    active_app = app
                    active_win = win
                    break
            except Exception:
                continue
        if active_win is not None:
            break

    if active_win is None:
        return {"ok": False, "error": "no active AT-SPI2 window found", "elements": []}

    app_name = active_app.get_name() or "Desktop"
    win_title = active_win.get_name() or app_name
    try:
        pid = int(active_app.get_process_id())
    except Exception:
        pid = 0

    elements = []
    queue = [(active_win, "")]
    visited = 0

    while queue and len(elements) < MAX_ELEMENTS and visited < 500:
        node, parent_label = queue.pop(0)
        visited += 1
        try:
            role_name = (node.get_role_name() or "").lower()
            name = (node.get_name() or "").strip()
            ss = node.get_state_set()
            visible = ss.contains(Atspi.StateType.SHOWING) and ss.contains(Atspi.StateType.VISIBLE)
            enabled = ss.contains(Atspi.StateType.ENABLED) and ss.contains(Atspi.StateType.SENSITIVE)
            focused = ss.contains(Atspi.StateType.FOCUSED)
            checked = ss.contains(Atspi.StateType.CHECKED)

            if visible and role_name in INTERACTIVE_ROLES and (name or role_name in ("text", "entry", "password text")):
                is_secure = role_name == "password text" or "password" in name.lower()
                mapped_role = ROLE_MAP.get(role_name, "element")
                if mapped_role == "textfield" and ("search" in name.lower()):
                    mapped_role = "searchfield"
                elif mapped_role == "textfield" and ("address" in name.lower() or "url" in name.lower()):
                    mapped_role = "addressbar"

                x = y = w = h = 0
                try:
                    comp = node.get_component_iface()
                    if comp:
                        ext = comp.get_extents(Atspi.CoordType.SCREEN)
                        x, y, w, h = int(ext.x), int(ext.y), int(ext.width), int(ext.height)
                except Exception:
                    pass

                val = ""
                if not is_secure and mapped_role in ("textfield", "searchfield", "addressbar"):
                    try:
                        ti = node.get_text_iface()
                        if ti:
                            val = (ti.get_text(0, min(120, ti.get_character_count())) or "").strip()
                    except Exception:
                        pass

                elements.append({
                    "id": len(elements) + 1,
                    "role": mapped_role,
                    "label": name[:80],
                    "value": val[:80],
                    "parent": parent_label[:40],
                    "x": x,
                    "y": y,
                    "w": w,
                    "h": h,
                    "enabled": bool(enabled),
                    "focused": bool(focused),
                    "is_secure": bool(is_secure),
                    "checked": bool(checked) if mapped_role in ("switch", "checkbox") else None,
                })

            next_parent = name if name else parent_label
            child_count = min(node.get_child_count(), 64)
            for c_idx in range(child_count):
                child = node.get_child_at_index(c_idx)
                if child:
                    queue.append((child, next_parent))
        except Exception:
            continue

    return {
        "ok": True,
        "app_name": app_name,
        "pid": pid,
        "window_title": win_title,
        "elements": elements,
    }


def png_to_ppm_downscaled(png_path: str, ppm_path: str, max_width: int = 640) -> bool:
    """Converts a captured PNG into a downscaled RGB P6 PPM for fast Rust FrameBuffer + PrivacyShield masking."""
    # 1. GdkPixbuf (already installed with python3-gi on Pop!_OS / Ubuntu / GNOME)
    try:
        import gi

        gi.require_version("GdkPixbuf", "2.0")
        from gi.repository import GdkPixbuf

        pb = GdkPixbuf.Pixbuf.new_from_file(png_path)
        w, h = pb.get_width(), pb.get_height()
        if w > max_width > 0:
            new_h = max(1, int(h * max_width / w))
            pb = pb.scale_simple(max_width, new_h, GdkPixbuf.InterpType.BILINEAR)
            w, h = pb.get_width(), pb.get_height()
        n_ch = pb.get_n_channels()
        rs = pb.get_rowstride()
        pixels = pb.get_pixels()
        out = bytearray(f"P6\n{w} {h}\n255\n".encode("ascii"))
        if n_ch == 3 and rs == w * 3:
            out.extend(pixels)
        else:
            for y in range(h):
                row_start = y * rs
                for x in range(w):
                    off = row_start + x * n_ch
                    out.extend(pixels[off : off + 3])
        with open(ppm_path, "wb") as f:
            f.write(out)
        return True
    except Exception:
        pass

    # 2. ImageMagick convert fallback
    if shutil.which("convert"):
        try:
            res = subprocess.run(
                ["convert", png_path, "-resize", f"{max_width}x>", "-depth", "8", f"ppm:{ppm_path}"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=4,
            )
            if res.returncode == 0 and os.path.exists(ppm_path) and os.path.getsize(ppm_path) > 32:
                return True
        except Exception:
            pass

    # 3. Pillow fallback
    try:
        from PIL import Image

        img = Image.open(png_path).convert("RGB")
        if img.width > max_width > 0:
            new_h = max(1, int(img.height * max_width / img.width))
            img = img.resize((max_width, new_h))
        with open(ppm_path, "wb") as f:
            f.write(f"P6\n{img.width} {img.height}\n255\n".encode("ascii"))
            f.write(img.tobytes())
        return True
    except Exception:
        return False


def atspi_interact(action: str, target_id: int, text: str = "") -> dict:
    """Directly presses or types into an AT-SPI2 element on Wayland/X11 with ZERO root or uinput!"""
    try:
        import gi

        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi
    except Exception as exc:
        return {"ok": False, "error": f"AT-SPI2 unavailable: {exc}"}

    desktop = Atspi.get_desktop(0)
    active_win = None
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if not app:
            continue
        for j in range(app.get_child_count()):
            win = app.get_child_at_index(j)
            if not win:
                continue
            try:
                if win.get_state_set().contains(Atspi.StateType.ACTIVE):
                    active_win = win
                    break
            except Exception:
                continue
        if active_win is not None:
            break
    if active_win is None:
        return {"ok": False, "error": "no active window"}

    queue = [active_win]
    visited = 0
    seen_id = 0
    target_node = None
    while queue and seen_id < MAX_ELEMENTS and visited < 500:
        node = queue.pop(0)
        visited += 1
        try:
            role_name = (node.get_role_name() or "").lower()
            name = (node.get_name() or "").strip()
            ss = node.get_state_set()
            visible = ss.contains(Atspi.StateType.SHOWING) and ss.contains(Atspi.StateType.VISIBLE)
            if visible and role_name in INTERACTIVE_ROLES and (name or role_name in ("text", "entry", "password text")):
                seen_id += 1
                if seen_id == target_id:
                    target_node = node
                    break
            for c_idx in range(min(node.get_child_count(), 64)):
                child = node.get_child_at_index(c_idx)
                if child:
                    queue.append(child)
        except Exception:
            continue

    if target_node is None:
        return {"ok": False, "error": f"element #{target_id} not found"}

    try:
        if action == "press":
            act = target_node.get_action_iface()
            if act and act.get_n_actions() > 0:
                ok = bool(act.do_action(0))
                return {"ok": ok, "detail": f"atspi do_action(0) on #{target_id}"}
            return {"ok": False, "error": "no AT-SPI2 action interface"}
        elif action == "type":
            comp = target_node.get_component_iface()
            if comp:
                try:
                    comp.grab_focus()
                except Exception:
                    pass
            ed = target_node.get_editable_text_iface()
            if ed:
                ok = bool(ed.set_text_contents(text))
                if not ok:
                    ok = bool(ed.insert_text(0, text, len(text)))
                return {"ok": ok, "detail": f"atspi editable_text on #{target_id}"}
            return {"ok": False, "error": "no AT-SPI2 editable text interface"}
    except Exception as exc:
        return {"ok": False, "error": str(exc)}
    return {"ok": False, "error": "unsupported action"}


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: linux_atspi.py snapshot|press|type|screenshot|screenshot_ppm ..."}))
        sys.exit(1)
    cmd = sys.argv[1]
    if cmd == "snapshot":
        print(json.dumps(collect_atspi_snapshot(), ensure_ascii=False))
    elif cmd == "press" and len(sys.argv) >= 3:
        res = atspi_interact("press", int(sys.argv[2]))
        print(json.dumps(res, ensure_ascii=False))
        sys.exit(0 if res.get("ok") else 1)
    elif cmd == "type" and len(sys.argv) >= 4:
        res = atspi_interact("type", int(sys.argv[2]), sys.argv[3])
        print(json.dumps(res, ensure_ascii=False))
        sys.exit(0 if res.get("ok") else 1)
    elif cmd == "screenshot" and len(sys.argv) >= 3:
        ok = capture_wayland_or_x11_screenshot(sys.argv[2])
        print(json.dumps({"ok": ok, "path": sys.argv[2]}))
        sys.exit(0 if ok else 1)
    elif cmd == "screenshot_ppm" and len(sys.argv) >= 3:
        out_ppm = sys.argv[2]
        max_w = int(sys.argv[3]) if len(sys.argv) >= 4 else 640
        tmp_png = out_ppm + ".tmp.png"
        ok = False
        try:
            if capture_wayland_or_x11_screenshot(tmp_png):
                ok = png_to_ppm_downscaled(tmp_png, out_ppm, max_w)
        finally:
            if os.path.exists(tmp_png):
                try:
                    os.remove(tmp_png)
                except OSError:
                    pass
        print(json.dumps({"ok": ok, "path": out_ppm}))
        sys.exit(0 if ok else 1)
    else:
        print(json.dumps({"ok": False, "error": f"unknown command {cmd}"}))
        sys.exit(1)


if __name__ == "__main__":
    main()
