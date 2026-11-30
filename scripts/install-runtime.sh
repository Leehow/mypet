#!/usr/bin/env bash
set -euo pipefail

PET_HOME="${PET_HOME:-$HOME/.pet}"

mkdir -p \
  "$PET_HOME/live" \
  "$PET_HOME/run" \
  "$PET_HOME/workbench/runs" \
  "$PET_HOME/workbench/tools" \
  "$PET_HOME/workbench/browser-profile" \
  "$PET_HOME/crucible/cases" \
  "$PET_HOME/crucible/logs"

CONFIG_FILE="$PET_HOME/live/config.toml"
if [[ ! -f "$CONFIG_FILE" ]]; then
  cat > "$CONFIG_FILE" <<'EOF'
# Cyber-Pet Runtime Configuration (~/.pet/live/config.toml)

[organism]
name = "Neko-01"
archetype = "geek_builder" # geek_builder | surfing_gossip | aloof_minimalist
evolution_mode = "conservative" # conservative | autonomous
post_op_observation_secs = 1800

[duty_roster]
# 0 = Mon .. 6 = Sun
workdays = [0, 1, 2, 3, 4]
start_hour = 9
start_minute = 30
end_hour = 18
end_minute = 30

[hormone_cycle]
enabled = true
cycle_length_days = 28
# Current day in cycle (1..=28)
initial_day = 10

[llm]
# provider: "auto" | "grok-cli" | "opencode-go" | "openai" | "ollama" | "offline"
# - grok-cli:    reads ~/.grok/auth.json (run `grok login`), calls cli-chat-proxy.grok.com
# - opencode-go: reads OPENCODE_GO_API_KEY env or opencode_api_key below, calls opencode.ai/inference/go/v1
# - auto:        prefers DeepSeek V4.1 Flash for fast/tired turns and Grok 4.7 for deep reasoning
provider = "auto"
model = ""
reasoning_effort = ""
grok_model = "grok-4.7-build-fast"
grok_reasoning = "low"
opencode_model = "deepseek-v4.1-flash"
opencode_reasoning = "none"
opencode_api_key = ""
aux_provider = "auto"
base_url = ""
timeout_secs = 180

[headless_browser]
enabled = true
# Leave empty to auto-discover Chrome/Chromium on macOS
chrome_path = ""
idle_surf_enabled = true
surf_interval_secs = 180
seed_urls = [
  "https://news.ycombinator.com/",
  "https://github.com/trending",
  "https://lobste.rs/",
  "https://blog.rust-lang.org/"
]
blocked_domains = [
  "1password.com",
  "icloud.com",
  "paypal.com"
]

[evolver]
surgeon = "agy" # agy | claude-code | codex
repo_root = ""
EOF
  echo "Created default config at $CONFIG_FILE"
else
  echo "Config already exists at $CONFIG_FILE"
fi

echo "Initialized Cyber-Pet runtime directory layout at $PET_HOME"
