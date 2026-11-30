#!/usr/bin/env bash
set -euo pipefail

# Optional high-FPS video -> APNG/GIF animation pipeline via `grok` CLI (`image_to_video`).
# Note: xAI's `image_to_video` requires ZDR (/privacy) to be disabled or a user storage bucket configured in Grok.
if [[ $# -lt 2 ]]; then
  echo "Usage: generate-dafeiyu-video.sh <mood_id> <motion_prompt> [out_dir]"
  exit 1
fi

MOOD="$1"
MOTION_DESC="$2"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
OUT_DIR="${3:-$HOME/.pet/live/sprites}"
SEED_IMG="$ROOT_DIR/assets/video_seeds/seed_${MOOD}.png"
RAW_MP4="$HOME/.pet/workbench/runs/${MOOD}_$(date +%s).mp4"

mkdir -p "$(dirname "$RAW_MP4")" "$OUT_DIR"
GROK_BIN="$(command -v grok || echo "$HOME/.local/bin/grok")"

"$GROK_BIN" -p "Use image_to_video with input image '${SEED_IMG}' to animate this chibi blue whale maid girl: ${MOTION_DESC}. Keep camera static, character centered, and flat bright green (#00FF00) background. Save mp4 to '${RAW_MP4}'." \
  -m grok-4.7-build-fast --reasoning-effort low --always-approve --no-memory --no-subagents --disable-web-search

PYTHON_BIN="$(command -v python3 || echo "/opt/miniconda3/bin/python3")"
"$PYTHON_BIN" "$SCRIPT_DIR/video_to_anim.py" "$RAW_MP4" "$OUT_DIR/${MOOD}.apng" "$ROOT_DIR/assets/gifs/${MOOD}.gif" 15
