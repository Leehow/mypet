#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_DIR="$ROOT_DIR/web-remote"
SSH_HOST="${REMOTE_UI_SSH_HOST:-}"
REMOTE_DIR="${REMOTE_UI_DIR:-/opt/relay/apps/dafeiyu}"

if [[ -z "$SSH_HOST" ]]; then
  echo "Usage: REMOTE_UI_SSH_HOST=user@your-relay-host [REMOTE_UI_DIR=/opt/relay/apps/dafeiyu] ./scripts/deploy-remote-ui.sh" >&2
  exit 1
fi

if [[ ! -f "$SRC_DIR/index.html" ]]; then
  echo "Error: $SRC_DIR/index.html not found" >&2
  exit 1
fi

echo "==> Syncing $SRC_DIR -> $SSH_HOST:$REMOTE_DIR (no relay restart required)..."
ssh "$SSH_HOST" "mkdir -p '$REMOTE_DIR'"
rsync -avz --delete "$SRC_DIR/" "$SSH_HOST:$REMOTE_DIR/"
ssh "$SSH_HOST" "ls -la '$REMOTE_DIR'"
echo "✅ Deployed DaFeiYu remote Web UI to $SSH_HOST:$REMOTE_DIR"
