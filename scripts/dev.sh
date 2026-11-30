#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PET_HOME="${PET_HOME:-$HOME/.pet}"

"$ROOT_DIR/scripts/install-runtime.sh"

echo "==> Building Rust kernel workspace (pet-stem + pet-kernel + petctl)..."
(cd "$ROOT_DIR/kernel" && cargo build --release --bin pet-stem --bin pet-kernel --bin petctl)

ln -sf "$ROOT_DIR/kernel/target/release/pet-kernel" "$PET_HOME/live/pet-kernel-active"

echo "==> Building macOS SwiftUI shell..."
(cd "$ROOT_DIR/macos-shell" && swift build -c release)

echo "==> Starting pet-stem (Ring 0 Immortal Brainstem)..."
export PET_REPO_ROOT="$ROOT_DIR"
export PET_KERNEL_BIN="$PET_HOME/live/pet-kernel-active"
export RUST_LOG="${RUST_LOG:-info}"

"$ROOT_DIR/kernel/target/release/pet-stem" &
STEM_PID=$!

cleanup() {
  echo "==> Shutting down pet-stem (PID $STEM_PID)..."
  kill "$STEM_PID" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

for _ in $(seq 1 50); do
  if [[ -S "$PET_HOME/run/stem.sock" ]]; then
    break
  fi
  sleep 0.1
done

echo "==> Launching CyberPet macOS Shell..."
"$ROOT_DIR/macos-shell/.build/release/CyberPetShell"
