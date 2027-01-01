#!/usr/bin/env bash
# Just Ask — Complete One-Time Setup for Linux Laptops (Pop!_OS / Ubuntu / Debian / Fedora / Arch)
set -euo pipefail

echo "============================================================"
echo "  Just Ask — Linux One-Time Setup (X11 & Wayland)"
echo "============================================================"

INSTALL_BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/just-ask"
SYSTEMD_DIR="${HOME}/.config/systemd/user"
mkdir -p "$INSTALL_BIN_DIR" "$APP_DIR" "$SYSTEMD_DIR"

SCRIPT_PATH="${BASH_SOURCE[0]:-}"
ROOT_DIR=""
if [ -n "$SCRIPT_PATH" ] && [ -f "$SCRIPT_PATH" ]; then
  SCRIPT_DIR="$(cd "$(dirname "$SCRIPT_PATH")" && pwd)"
  ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
fi

# 1. Install Linux desktop, Wayland/X11 input, AT-SPI2, audio & Python utilities
echo "[1/4] Checking Linux desktop, Wayland/X11 input & microphone utilities..."
if command -v apt-get >/dev/null 2>&1; then
  MISSING_PKGS=()
  for pair in "xdotool:xdotool" "ydotool:ydotool" "wl-copy:wl-clipboard" "wtype:wtype" "grim:grim" "xclip:xclip" "notify-send:libnotify-bin" "curl:curl" "git:git" "arecord:alsa-utils" "parec:pulseaudio-utils"; do
    bin="${pair%%:*}"
    pkg="${pair##*:}"
    if ! command -v "$bin" >/dev/null 2>&1; then
      MISSING_PKGS+=("$pkg")
    fi
  done
  SYS_PY="/usr/bin/python3"
  [ -x "$SYS_PY" ] || SYS_PY="python3"
  if ! "$SYS_PY" -c "import gi; gi.require_version('Atspi', '2.0'); gi.require_version('Gtk', '3.0'); import cairo" >/dev/null 2>&1; then
    MISSING_PKGS+=("python3-gi" "python3-gi-cairo" "gir1.2-atspi-2.0" "gir1.2-gtk-3.0")
  fi
  if [ -n "${WAYLAND_DISPLAY:-}" ] && ! "$SYS_PY" -c "import gi; gi.require_version('GtkLayerShell', '0.1')" >/dev/null 2>&1; then
    MISSING_PKGS+=("gir1.2-gtklayershell-0.1")
  fi
  if ! python3 -m venv --help >/dev/null 2>&1; then
    MISSING_PKGS+=("python3-venv" "python3-pip")
  fi
  if [ "${#MISSING_PKGS[@]}" -gt 0 ]; then
    echo "  -> Installing missing packages: ${MISSING_PKGS[*]}"
    sudo apt-get update -qq || true
    sudo apt-get install -y "${MISSING_PKGS[@]}" || true
  else
    echo "  -> All Linux Wayland/X11 & audio utilities already installed!"
  fi
  # Configure /dev/uinput permissions so ydotool works IMMEDIATELY on Pop!_OS Wayland!
  if [ -n "${WAYLAND_DISPLAY:-}" ] && command -v ydotool >/dev/null 2>&1; then
    if ! groups | grep -qw input; then
      sudo usermod -aG input "$USER" || true
    fi
    echo 'KERNEL=="uinput", MODE="0666", GROUP="input", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/80-just-ask-uinput.rules >/dev/null || true
    sudo modprobe uinput 2>/dev/null || true
    sudo udevadm control --reload-rules 2>/dev/null || true
    sudo udevadm trigger /dev/uinput 2>/dev/null || true
    [ -e /dev/uinput ] && sudo chmod 0666 /dev/uinput 2>/dev/null || true
    if command -v ydotoold >/dev/null 2>&1 && ! pgrep -x ydotoold >/dev/null 2>&1; then
      (nohup ydotoold >/dev/null 2>&1 &) || true
    fi
  fi
elif command -v dnf >/dev/null 2>&1; then
  sudo dnf install -y xdotool xclip libnotify curl git python3 alsa-utils pulseaudio-utils || true
elif command -v pacman >/dev/null 2>&1; then
  sudo pacman -Sy --noconfirm xdotool xclip libnotify curl git python alsa-utils libpulse || true
fi

# 2. Install `just-ask` binary (prebuilt GitHub Release -> local source -> auto-clone & build)
echo "[2/4] Installing Just Ask binary..."
RELEASE_URL="https://github.com/dhruvil29/just-ask/releases/latest/download/just-ask-linux-x86_64.tar.gz"
INSTALLED_BIN=0

ensure_modern_rust() {
  if [ -f "${HOME}/.cargo/env" ]; then
    # shellcheck source=/dev/null
    source "${HOME}/.cargo/env"
  fi
  local need_rustup=0
  if ! command -v cargo >/dev/null 2>&1; then
    need_rustup=1
  else
    local ver
    ver="$(rustc --version 2>/dev/null | awk '{print $2}')"
    local minor
    minor="$(echo "$ver" | cut -d. -f2)"
    if [ -n "$minor" ] && [ "$minor" -lt 85 ]; then
      echo "  -> Detected older rustc ($ver); installing modern Rust stable via rustup..."
      need_rustup=1
    fi
  fi
  if [ "$need_rustup" -eq 1 ]; then
    if command -v rustup >/dev/null 2>&1; then
      rustup update stable
      rustup default stable
    else
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
      # shellcheck source=/dev/null
      source "${HOME}/.cargo/env"
    fi
  fi
}

if [ -n "$ROOT_DIR" ] && [ -f "$ROOT_DIR/Cargo.toml" ]; then
  echo "  -> Building latest optimized binary from local checkout ($ROOT_DIR)..."
  ensure_modern_rust
  cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --release --bin just-ask
  cp "$ROOT_DIR/target/release/just-ask" "$INSTALL_BIN_DIR/just-ask"
  INSTALLED_BIN=1
fi

if [ "$INSTALLED_BIN" -eq 0 ]; then
  echo "  -> Checking for prebuilt Linux x86_64 release binary..."
  if curl -fsSL "$RELEASE_URL" -o /tmp/just-ask-linux.tar.gz 2>/dev/null; then
    tar -xzf /tmp/just-ask-linux.tar.gz -C "$INSTALL_BIN_DIR"
    rm -f /tmp/just-ask-linux.tar.gz
    INSTALLED_BIN=1
    echo "  -> Downloaded prebuilt binary!"
  fi
fi

if [ "$INSTALLED_BIN" -eq 0 ]; then
  echo "  -> Building optimized binary from GitHub source (takes ~15s)..."
  ensure_modern_rust
  SRC_DIR="${APP_DIR}/src"
  if [ -d "$SRC_DIR/.git" ]; then
    git -C "$SRC_DIR" pull --ff-only
  else
    rm -rf "$SRC_DIR"
    git clone --depth 1 https://github.com/dhruvil29/just-ask.git "$SRC_DIR"
  fi
  ROOT_DIR="$SRC_DIR"
  cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --release --bin just-ask
  cp "$ROOT_DIR/target/release/just-ask" "$INSTALL_BIN_DIR/just-ask"
  INSTALLED_BIN=1
fi
chmod +x "$INSTALL_BIN_DIR/just-ask"
echo "  -> Installed binary at: $INSTALL_BIN_DIR/just-ask"

# 3. Set up privacy-locked local multilingual ASR server, AT-SPI2 helper & Native Desktop App
echo "[3/4] Setting up local ASR server, AT-SPI2 bridge & Native Desktop App..."
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"
DESKTOP_DIR="${HOME}/.local/share/applications"
mkdir -p "$ICON_DIR" "$DESKTOP_DIR"

if [ -n "$ROOT_DIR" ] && [ -f "$ROOT_DIR/scripts/local_asr_server.py" ]; then
  cp "$ROOT_DIR/scripts/local_asr_server.py" "$APP_DIR/local_asr_server.py"
  [ -f "$ROOT_DIR/scripts/linux_atspi.py" ] && cp "$ROOT_DIR/scripts/linux_atspi.py" "$APP_DIR/linux_atspi.py"
  [ -f "$ROOT_DIR/apps/just_ask_gui.py" ] && cp "$ROOT_DIR/apps/just_ask_gui.py" "$APP_DIR/just_ask_gui.py"
  [ -f "$ROOT_DIR/apps/ai_cursor_overlay.py" ] && cp "$ROOT_DIR/apps/ai_cursor_overlay.py" "$APP_DIR/ai_cursor_overlay.py"
  [ -f "$ROOT_DIR/apps/just-ask-icon.svg" ] && cp "$ROOT_DIR/apps/just-ask-icon.svg" "$APP_DIR/just-ask-icon.svg"
else
  curl -fsSL "https://raw.githubusercontent.com/dhruvil29/just-ask/main/scripts/local_asr_server.py" -o "$APP_DIR/local_asr_server.py"
  curl -fsSL "https://raw.githubusercontent.com/dhruvil29/just-ask/main/scripts/linux_atspi.py" -o "$APP_DIR/linux_atspi.py"
  curl -fsSL "https://raw.githubusercontent.com/dhruvil29/just-ask/main/apps/just_ask_gui.py" -o "$APP_DIR/just_ask_gui.py"
  curl -fsSL "https://raw.githubusercontent.com/dhruvil29/just-ask/main/apps/ai_cursor_overlay.py" -o "$APP_DIR/ai_cursor_overlay.py"
  curl -fsSL "https://raw.githubusercontent.com/dhruvil29/just-ask/main/apps/just-ask-icon.svg" -o "$APP_DIR/just-ask-icon.svg"
fi
chmod +x "$APP_DIR/local_asr_server.py" "$APP_DIR/linux_atspi.py" "$APP_DIR/just_ask_gui.py" "$APP_DIR/ai_cursor_overlay.py"
[ -f "$APP_DIR/just-ask-icon.svg" ] && cp "$APP_DIR/just-ask-icon.svg" "$ICON_DIR/just-ask.svg"

# Create desktop launcher wrapper + Applications Menu entry (Terminal=false!)
cat > "$INSTALL_BIN_DIR/just-ask-app" <<EOF
#!/usr/bin/env bash
PY="/usr/bin/python3"
[ -x "\$PY" ] || PY="python3"
exec "\$PY" "${APP_DIR}/just_ask_gui.py" "\$@"
EOF
chmod +x "$INSTALL_BIN_DIR/just-ask-app"

cat > "$DESKTOP_DIR/just-ask.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Just Ask
GenericName=Voice & Vision Desktop Agent
Comment=Free multilingual hands-free desktop AI with custom colored AI cursor
Exec=${INSTALL_BIN_DIR}/just-ask-app
Icon=${ICON_DIR}/just-ask.svg
Terminal=false
Categories=Utility;Accessibility;AudioVideo;
Keywords=voice;ai;assistant;automation;hindi;gujarati;punjabi;
StartupNotify=true
EOF
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true

if [ ! -d "$APP_DIR/asr-venv" ]; then
  python3 -m venv "$APP_DIR/asr-venv"
fi
"$APP_DIR/asr-venv/bin/pip" install -q --upgrade pip faster-whisper

# 4. Install systemd --user services so Just Ask ASR + Voice stay up & running
echo "[4/4] Registering systemd user services..."
cat > "$SYSTEMD_DIR/just-ask-asr.service" <<EOF
[Unit]
Description=Just Ask Local Multilingual ASR Server (127.0.0.1:8178)
After=default.target

[Service]
EnvironmentFile=-%h/.config/just-ask/env
ExecStart=${APP_DIR}/asr-venv/bin/python ${APP_DIR}/local_asr_server.py
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
EOF

cat > "$SYSTEMD_DIR/just-ask-voice.service" <<EOF
[Unit]
Description=Just Ask Always-On Voice Desktop Agent
After=just-ask-asr.service graphical-session.target
Requires=just-ask-asr.service

[Service]
EnvironmentFile=-%h/.config/just-ask/env
ExecStart=${INSTALL_BIN_DIR}/just-ask voice --mode drive --lang auto
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF

if command -v systemctl >/dev/null 2>&1 && systemctl --user status >/dev/null 2>&1; then
  systemctl --user daemon-reload
  systemctl --user enable just-ask-asr.service || true
  systemctl --user restart just-ask-asr.service || true
  echo "  -> Restarted just-ask-asr.service (listening on 127.0.0.1:8178)"
fi

if ! grep -q '\.local/bin' "${HOME}/.bashrc" 2>/dev/null; then
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> "${HOME}/.bashrc"
fi
export PATH="$INSTALL_BIN_DIR:$PATH"

echo ""
"$INSTALL_BIN_DIR/just-ask" setup
echo ""
echo "============================================================"
echo "  SUCCESS! Just Ask Desktop App is installed!"
echo "  Open 'Just Ask' directly from your Applications Menu"
echo "  (no terminal needed!) or run: just-ask-app"
echo "============================================================"
