#!/usr/bin/env bash
# Just Ask — Complete One-Time Setup for Linux Laptops (Pop!_OS / Ubuntu / Debian / Fedora / Arch)
# Works both via `curl -fsSL ... | bash` AND from a local git clone!
set -euo pipefail

echo "============================================================"
echo "  Just Ask — Linux One-Time Setup (X11 & Wayland)"
echo "============================================================"

INSTALL_BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/just-ask"
SYSTEMD_DIR="${HOME}/.config/systemd/user"
mkdir -p "$INSTALL_BIN_DIR" "$APP_DIR" "$SYSTEMD_DIR"

# Safe resolution even when piped via `curl ... | bash` (where BASH_SOURCE is empty)
SCRIPT_PATH="${BASH_SOURCE[0]:-}"
ROOT_DIR=""
if [ -n "$SCRIPT_PATH" ] && [ -f "$SCRIPT_PATH" ]; then
  SCRIPT_DIR="$(cd "$(dirname "$SCRIPT_PATH")" && pwd)"
  ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
fi

# 1. Install Linux desktop, audio & Python utilities
echo "[1/4] Installing Linux desktop & microphone utilities..."
if command -v apt-get >/dev/null 2>&1; then
  sudo apt-get update -qq
  sudo apt-get install -y -qq \
    xdotool xclip libnotify-bin imagemagick curl git \
    python3-venv python3-pip alsa-utils pulseaudio-utils || true
elif command -v dnf >/dev/null 2>&1; then
  sudo dnf install -y xdotool xclip libnotify ImageMagick curl git python3 alsa-utils pulseaudio-utils || true
elif command -v pacman >/dev/null 2>&1; then
  sudo pacman -Sy --noconfirm xdotool xclip libnotify imagemagick curl git python alsa-utils libpulse || true
fi

# 2. Install `just-ask` binary (prebuilt GitHub Release -> local source -> auto-clone & build)
echo "[2/4] Installing Just Ask binary..."
RELEASE_URL="https://github.com/dhruvil29/just-ask/releases/latest/download/just-ask-linux-x86_64.tar.gz"
INSTALLED_BIN=0

if [ -n "$ROOT_DIR" ] && [ -f "$ROOT_DIR/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
  echo "  -> Building optimized release binary from local checkout..."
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
  else
    echo "  -> Prebuilt release not ready yet; building from GitHub source (takes ~15s)..."
    if ! command -v cargo >/dev/null 2>&1; then
      echo "  -> Installing Rust toolchain (rustup)..."
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
      # shellcheck source=/dev/null
      source "${HOME}/.cargo/env"
    fi
    SRC_DIR="${APP_DIR}/src"
    if [ -d "$SRC_DIR/.git" ]; then
      git -C "$SRC_DIR" pull --ff-only
    else
      rm -rf "$SRC_DIR"
      git clone --depth 1 https://github.com/dhruvil29/just-ask.git "$SRC_DIR"
    fi
    cargo build --manifest-path "$SRC_DIR/Cargo.toml" --release --bin just-ask
    cp "$SRC_DIR/target/release/just-ask" "$INSTALL_BIN_DIR/just-ask"
    ROOT_DIR="$SRC_DIR"
    INSTALLED_BIN=1
  fi
fi
chmod +x "$INSTALL_BIN_DIR/just-ask"

# 3. Set up privacy-locked local multilingual ASR server (127.0.0.1:8178)
echo "[3/4] Setting up local multilingual ASR server (EN, HI, GU, PA + 99 langs)..."
if [ -n "$ROOT_DIR" ] && [ -f "$ROOT_DIR/scripts/local_asr_server.py" ]; then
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
fi

# Ensure ~/.local/bin is in PATH for future shells
if ! grep -q '\.local/bin' "${HOME}/.bashrc" 2>/dev/null; then
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> "${HOME}/.bashrc"
fi
export PATH="$INSTALL_BIN_DIR:$PATH"

echo ""
"$INSTALL_BIN_DIR/just-ask" setup
echo ""
echo "============================================================"
echo "  Just Ask is installed and ready on your Linux laptop!"
echo "  First run:  export PATH=\"\$HOME/.local/bin:\$PATH\""
echo "  Check ASR:  curl -s http://127.0.0.1:8178/health"
echo "  Verify:     just-ask doctor && just-ask bench"
echo "  Speak now:  just-ask voice --mode drive --lang auto"
echo "============================================================"
