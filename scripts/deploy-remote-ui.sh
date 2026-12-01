#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_DIR="$ROOT_DIR/web-remote"
SSH_HOST="${DEEPWOOD_SSH_HOST:-deepwood-prod}"
REMOTE_DIR="/opt/pipiui-relay/apps/dafeiyu"

if [[ ! -f "$SRC_DIR/index.html" ]]; then
  echo "Error: $SRC_DIR/index.html not found" >&2
  exit 1
fi

echo "==> Syncing $SRC_DIR -> $SSH_HOST:$REMOTE_DIR (no relay restart required)..."
ssh "$SSH_HOST" "mkdir -p '$REMOTE_DIR'"
rsync -avz --delete "$SRC_DIR/" "$SSH_HOST:$REMOTE_DIR/"
ssh "$SSH_HOST" "chown -R pipiui-relay:pipiui-relay '$REMOTE_DIR' && ls -la '$REMOTE_DIR'"
echo "✅ Deployed DaFeiYu remote Web UI to $SSH_HOST:$REMOTE_DIR"
