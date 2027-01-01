#!/usr/bin/env bash
# Just Ask — Complete One-Time Setup for Linux Laptops (Ubuntu/Debian/Fedora/Arch, X11 & Wayland)
# Installs:
#   1. Prebuilt `just-ask` release binary (falls back to local cargo build if needed)
#   2. Linux desktop/audio tools (xdotool/xclip/libnotify/PipeWire or ALSA)
#   3. Local 100%-private multilingual ASR server (faster-whisper for EN/HI/GU/PA + 99 langs)
#   4. Optional systemd --user background services so Just Ask stays up and running automatically!
set -euo pipefail

echo "============================================================"
echo "  Just Ask — Linux One-Time Setup (X11 & Wayland)"
echo "============================================================"

INSTALL_BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/just-ask"
SYSTEMD_DIR="${HOME}/.config/systemd/user"
mkdir -p "$INSTALL_BIN_DIR" "$APP_DIR" "$SYSTEMD_DIR"

# 1. Install Linux desktop & microphone utilities
echo "[1/4] Checking Linux desktop & microphone utilities..."
if command -v apt-get >/dev/null 2>&1; then
  sudo apt-get update -qq
  sudo apt-get install -y -qq xdotool xclip libnotify-bin imagemagick curl python3-venv python3-pip alsa-utils || true
elif command -v dnf >/dev/null 2>&1; then
  sudo dnf install -y xdotool xclip libnotify ImageMagick curl python3 alsa-utils || true
elif command -v pacman >/dev/null 2>&1; then
  sudo pacman -Sy --noconfirm xdotool xclip libnotify imagemagick curl python alsa-utils || true
fi

# 2. Install `just-ask` binary (download prebuilt GitHub release or build from local checkout)
echo "[2/4] Installing Just Ask binary..."
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
RELEASE_URL="https://github.com/dhruvil29/just-ask/releases/latest/download/just-ask-linux-x86_64.tar.gz"

if [ -f "$ROOT_DIR/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
  echo "  -> Building optimized release binary from source..."
  cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --release --bin just-ask
  cp "$ROOT_DIR/target/release/just-ask" "$INSTALL_BIN_DIR/just-ask"
else
  echo "  -> Downloading prebuilt Linux x86_64 release binary..."
  curl -fsSL "$RELEASE_URL" | tar -xz -C "$INSTALL_BIN_DIR"
fi
chmod +x "$INSTALL_BIN_DIR/just-ask"

# 3. Set up privacy-locked local multilingual ASR server (127.0.0.1:8178)
echo "[3/4] Setting up local multilingual ASR server (EN, HI, GU, PA + 99 langs)..."
if [ -f "$ROOT_DIR/scripts/local_asr_server.py" ]; then
  cp "$ROOT_DIR/scripts/local_asr_server.py" "$APP_DIR/local_asr_server.py"
else
  curl -fsSL "https://raw.githubusercontent.com/dhruvil29/just-ask/main/scripts/local_asr_server.py" -o "$APP_DIR/local_asr_server.py"
fi
chmod +x "$APP_DIR/local_asr_server.py"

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
ExecStart=${INSTALL_BIN_DIR}/just-ask voice --mode drive --lang auto
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF

if command -v systemctl >/dev/null 2>&1 && systemctl --user status >/dev/null 2>&1; then
  systemctl --user daemon-reload
  systemctl --user enable --now just-ask-asr.service
  echo "  -> Started just-ask-asr.service (listening on 127.0.0.1:8178)"
  echo "  -> To start hands-free voice automatically on login, run:"
  echo "     systemctl --user enable --now just-ask-voice.service"
fi

# Ensure ~/.local/bin is in PATH
if [[ ":$PATH:" != *":$INSTALL_BIN_DIR:"* ]]; then
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> "${HOME}/.bashrc"
  export PATH="$INSTALL_BIN_DIR:$PATH"
fi

echo ""
"$INSTALL_BIN_DIR/just-ask" setup
echo ""
echo "============================================================"
echo "  Just Ask is installed and ready on your Linux laptop!"
echo "  Start speaking right now:  just-ask voice --mode drive"
echo "  Or with wake-word:         just-ask voice --wake-word"
echo "  Or run a benchmark check:  just-ask bench"
echo "============================================================"
