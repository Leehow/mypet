#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 2 ]]; then
  echo "Usage: generate-dafeiyu-sprites.sh <mood_id> <action_prompt> [out_dir]"
  exit 1
fi

MOOD="$1"
ACTION_DESC="$2"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
OUT_DIR="${3:-$HOME/.pet/live/sprites}"
if [[ -f "$SCRIPT_DIR/reference_dafeiyu.jpg" ]]; then
  REF_IMG="$SCRIPT_DIR/reference_dafeiyu.jpg"
  PROC_PY="$SCRIPT_DIR/process_sprites.py"
else
  REF_IMG="$ROOT_DIR/assets/reference_dafeiyu.jpg"
  PROC_PY="$ROOT_DIR/scripts/process_sprites.py"
fi
RAW_OUT="$HOME/.pet/workbench/runs/raw_${MOOD}_$(date +%s).png"

mkdir -p "$(dirname "$RAW_OUT")" "$OUT_DIR"

GROK_BIN="$(command -v grok || echo "$HOME/.local/bin/grok")"
PROMPT="Use image_edit with input image '${REF_IMG}' to generate a 2x2 sprite sheet (4 animation frames in 2x2 layout, NO grid lines, NO text, NO speech bubbles) of this exact chibi blue whale maid girl 'DaFeiYu' (deep blue wavy hair with ahoge, white ruffled maid headband, blue whale-fin ears with light blue bows, dark navy and white maid dress with tiny blue whale on apron, blue whale tail). Emotion/Action: ${ACTION_DESC}. Full body centered in each quadrant with generous padding, clean anime cel-shaded outlines, completely flat uniform bright lime green (#00FF00) background, no shadows. Save to '${RAW_OUT}'."

"$GROK_BIN" -p "$PROMPT" -m grok-4.7-build-fast --reasoning-effort low --always-approve --no-memory --no-subagents --disable-web-search

PYTHON_BIN="$(command -v python3 || echo "/opt/miniconda3/bin/python3")"
"$PYTHON_BIN" "$PROC_PY" "$RAW_OUT" "$OUT_DIR" "$MOOD"
echo "Successfully generated and processed DaFeiYu sprites for ${MOOD} into ${OUT_DIR}"
