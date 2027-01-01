#!/usr/bin/env bash
# Just Ask — 1-Time Setup Installer for macOS (Apple Silicon / Intel) & Linux (X11 / Wayland)
set -euo pipefail

echo "=== Just Ask 1-Time Setup (macOS / Linux) ==="
OS="$(uname -s)"
ARCH="$(uname -m)"
echo "Detected: $OS ($ARCH)"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

if ! command -v cargo >/dev/null 2>&1; then
  echo "Installing Rust toolchain..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  # shellcheck source=/dev/null
  source "$HOME/.cargo/env"
fi

echo "Building optimized Just Ask single binary (zero third-party supply-chain dependencies)..."
cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --release --bin just-ask

INSTALL_DIR="${HOME}/.local/bin"
mkdir -p "$INSTALL_DIR"
cp "$ROOT_DIR/target/release/just-ask" "$INSTALL_DIR/just-ask"
chmod +x "$INSTALL_DIR/just-ask"

echo "Installed to: $INSTALL_DIR/just-ask"
"$INSTALL_DIR/just-ask" setup
