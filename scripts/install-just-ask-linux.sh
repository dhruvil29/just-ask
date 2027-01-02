#!/usr/bin/env bash
# Just Ask v3.0 — One-Time Setup for Linux (Pop!_OS Wayland / Ubuntu / Debian)
# Installs:
#   1. Just Ask Python Multi-Model Brain (MIT, derived from Freefall)
#   2. Native Rust Linux Wayland xdg-desktop-portal (ScreenCast + RemoteDesktop + PipeWire + AT-SPI) client
#   3. Native Non-Blocking GTK3 Desktop App + Custom Colored AI Cursor + Applications Menu icon
set -euo pipefail

echo "============================================================"
echo "  Just Ask v3.0 — Linux Setup (Wayland Portal + Multi-AI)"
echo "============================================================"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
INSTALL_BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/just-ask"
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"
DESKTOP_DIR="${HOME}/.local/share/applications"
mkdir -p "$INSTALL_BIN_DIR" "$APP_DIR" "$ICON_DIR" "$DESKTOP_DIR"

echo "[1/4] Installing system dependencies (GTK3, Cairo, PipeWire, PortAudio, Wayland LayerShell)..."
if command -v apt-get >/dev/null 2>&1; then
  sudo apt-get update -qq || true
  sudo apt-get install -y \
    python3-venv python3-pip python3-gi python3-gi-cairo \
    gir1.2-gtk-3.0 gir1.2-atspi-2.0 gir1.2-gtklayershell-0.1 \
    libpipewire-0.3-dev libclang-dev pkg-config portaudio19-dev \
    curl git || true
fi

echo "[2/4] Setting up Just Ask Python environment & Multi-Model Brain..."
VENV_DIR="${APP_DIR}/venv"
if [ ! -d "$VENV_DIR" ]; then
  # --system-site-packages lets the venv use system GTK3/Cairo/GtkLayerShell cleanly!
  /usr/bin/python3 -m venv --system-site-packages "$VENV_DIR"
fi
"$VENV_DIR/bin/pip" install -q --upgrade pip
"$VENV_DIR/bin/pip" install -q -e "${ROOT_DIR}[voice]"

ln -sf "$VENV_DIR/bin/just-ask" "$INSTALL_BIN_DIR/just-ask"

echo "[3/4] Building native Linux Wayland xdg-desktop-portal + PipeWire + AT-SPI client..."
if [ -f "${HOME}/.cargo/env" ]; then
  # shellcheck source=/dev/null
  source "${HOME}/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  # shellcheck source=/dev/null
  source "${HOME}/.cargo/env"
fi
if cargo build --release --manifest-path "${ROOT_DIR}/clients/Cargo.toml" -p freefall-linux --features pipewire; then
  cp "${ROOT_DIR}/clients/target/release/freefall-linux" "$INSTALL_BIN_DIR/just-ask-linux"
  ln -sf "$INSTALL_BIN_DIR/just-ask-linux" "$INSTALL_BIN_DIR/freefall-linux"
  chmod +x "$INSTALL_BIN_DIR/just-ask-linux"
  echo "  -> Built native Wayland Portal + PipeWire client at $INSTALL_BIN_DIR/just-ask-linux"
else
  echo "  -> PipeWire feature build skipped; building standard Wayland/X11 client..."
  cargo build --release --manifest-path "${ROOT_DIR}/clients/Cargo.toml" -p freefall-linux || true
  if [ -f "${ROOT_DIR}/clients/target/release/freefall-linux" ]; then
    cp "${ROOT_DIR}/clients/target/release/freefall-linux" "$INSTALL_BIN_DIR/just-ask-linux"
    ln -sf "$INSTALL_BIN_DIR/just-ask-linux" "$INSTALL_BIN_DIR/freefall-linux"
    chmod +x "$INSTALL_BIN_DIR/just-ask-linux"
  fi
fi

echo "[4/4] Registering 'Just Ask' Desktop App & Applications Menu Icon..."
cp "${ROOT_DIR}/assets/just-ask-icon.svg" "$ICON_DIR/just-ask.svg"

cat > "$INSTALL_BIN_DIR/just-ask-app" <<EOF
#!/usr/bin/env bash
exec "${VENV_DIR}/bin/python" -m just_ask app "\$@"
EOF
chmod +x "$INSTALL_BIN_DIR/just-ask-app"

cat > "$DESKTOP_DIR/just-ask.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Just Ask
GenericName=Multi-Model Voice & Vision Desktop Agent
Comment=Use multiple AI models (Groq, Gemini, Claude, OpenAI, OpenRouter, Ollama) with a non-blocking colored AI cursor
Exec=${INSTALL_BIN_DIR}/just-ask-app
Icon=${ICON_DIR}/just-ask.svg
Terminal=false
Categories=Utility;Accessibility;AudioVideo;
Keywords=ai;voice;assistant;multi-model;automation;
StartupNotify=true
EOF
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true

if ! grep -q '\.local/bin' "${HOME}/.bashrc" 2>/dev/null; then
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> "${HOME}/.bashrc"
fi

echo ""
echo "============================================================"
echo "  SUCCESS! Just Ask v3.0 is installed!"
echo "  Press Super and search 'Just Ask' (no terminal needed!)"
echo "  1. Open 'AI Models (Multi-Model)' to add your AI models"
echo "  2. Open 'AI Cursor & Overlay' to pick your AI cursor color"
echo "============================================================"
