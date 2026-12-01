use anyhow::{Context, Result};
use async_trait::async_trait;
use pet_memory::{EvolvableToolRecord, MemoryStore};
use pet_spine::{LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel};
use std::path::PathBuf;
use tokio::process::Command;
use uuid::Uuid;

const KNOWN_CLI_TOOLS: &[(&str, &str)] = &[
    ("codex", "OpenAI Codex CLI coding & automation agent (`codex exec \"...\"` / interactive `codex`)"),
    ("claude", "Anthropic Claude Code CLI (`claude -p \"...\"` / interactive `claude`)"),
    ("grok", "xAI Grok Build CLI (`grok -p \"...\"` / interactive `grok`)"),
    ("agy", "Antigravity CLI (`agy -p \"...\"`)"),
    ("tmux", "Terminal multiplexer for managing persistent shell sessions"),
    ("rg", "Fast recursive regex search across files (ripgrep)"),
    ("fd", "Fast file finder alternative to find"),
    ("jq", "JSON processor and query CLI"),
    ("ffmpeg", "Audio/video transcoding and inspection"),
    ("git", "Git version control operations"),
    ("gh", "GitHub CLI for issues, PRs, and repositories"),
    ("uv", "Ultra-fast Python script & environment runner"),
    ("cargo", "Rust package manager and compiler"),
    ("python3", "Python 3 interpreter"),
    ("node", "Node.js runtime"),
    ("npm", "Node.js package manager"),
    ("brew", "Homebrew package manager for macOS"),
    ("curl", "HTTP transfer utility"),
    ("osascript", "macOS AppleScript / JXA automation bridge"),
    ("shortcuts", "macOS Shortcuts automation runner"),
    ("sips", "macOS scriptable image processing system"),
    ("mdfind", "macOS Spotlight instant metadata search"),
];

const DESTRUCTIVE_PATTERNS: &[&str] = &[
    "rm -rf",
    "rm -fr",
    "mkfs",
    "dd if=",
    "git push --force",
    "git push -f",
    "git reset --hard",
    "chmod -R 777",
    "shutdown",
    "osascript -e 'tell application \"Mail\"",
    "osascript -e 'tell application \"Messages\"",
];

/// First Hand: harvests native macOS CLI utilities, AppleScript, and Shortcuts (~0.5 ATP).
pub struct LocalHarvester {
    memory: MemoryStore,
}

impl LocalHarvester {
    pub fn new(memory: MemoryStore) -> Self {
        Self { memory }
    }

    /// Probes `$PATH` for installed CLI weapons and macOS Shortcuts, registering them into `evolvable_tools`.
    pub async fn harvest_host_tools(&self) -> Result<Vec<String>> {
        let mut discovered = Vec::new();

        for (bin, desc) in KNOWN_CLI_TOOLS {
            if let Some(path) = resolve_in_path(bin) {
                let help_hint = probe_version_hint(&path).await;
                let full_desc = if help_hint.is_empty() {
                    (*desc).to_string()
                } else {
                    format!("{desc} ({help_hint})")
                };
                let rec = EvolvableToolRecord {
                    tool_id: Uuid::new_v4().to_string(),
                    name: (*bin).to_string(),
                    description: full_desc,
                    input_json_schema: serde_json::json!({
                        "type": "object",
                        "properties": {
                            "args": { "type": "array", "items": { "type": "string" } },
                            "cwd": { "type": "string" }
                        }
                    })
                    .to_string(),
                    active_tier: "native_cli".to_string(),
                    active_artifact_path: path.to_string_lossy().to_string(),
                    fallback_script_path: None,
                    wasi_capabilities_json: None,
                    stamina_cost: 0.5,
                    call_count: 0,
                    success_count: 0,
                    avg_latency_ms: 15,
                };
                if self.memory.upsert_tool(&rec).is_ok() {
                    discovered.push((*bin).to_string());
                }
            }
        }

        // Also discover macOS Shortcuts if available
        if let Some(shortcuts_bin) = resolve_in_path("shortcuts") {
            if let Ok(out) = Command::new(&shortcuts_bin).arg("list").output().await {
                if out.status.success() {
                    let list = String::from_utf8_lossy(&out.stdout);
                    for name in list.lines().map(str::trim).filter(|s| !s.is_empty()).take(20) {
                        let tool_name = format!("shortcut:{}", name.replace(' ', "_"));
                        let rec = EvolvableToolRecord {
                            tool_id: Uuid::new_v4().to_string(),
                            name: tool_name.clone(),
                            description: format!("macOS Shortcut `{name}`"),
                            input_json_schema: serde_json::json!({
                                "type": "object",
                                "properties": { "input_text": { "type": "string" } }
                            })
                            .to_string(),
                            active_tier: "native_cli".to_string(),
                            active_artifact_path: shortcuts_bin.to_string_lossy().to_string(),
                            fallback_script_path: None,
                            wasi_capabilities_json: None,
                            stamina_cost: 0.6,
                            call_count: 0,
                            success_count: 0,
                            avg_latency_ms: 50,
                        };
                        if self.memory.upsert_tool(&rec).is_ok() {
                            discovered.push(tool_name);
                        }
                    }
                }
            }
        }

        tracing::info!(count = discovered.len(), "LocalHarvester cataloged native macOS tools");
        Ok(discovered)
    }

    pub fn is_destructive_command(tool_name: &str, args: &[String]) -> bool {
        let joined = format!("{} {}", tool_name, args.join(" ")).to_lowercase();
        if tool_name == "rm" && args.iter().any(|a| a.contains('r') || a.contains('f')) {
            return true;
        }
        DESTRUCTIVE_PATTERNS
            .iter()
            .any(|pat| joined.contains(&pat.to_lowercase()))
    }
}

#[async_trait]
impl LimbCapability for LocalHarvester {
    fn limb_id(&self) -> &'static str {
        "local_harvester"
    }

    fn estimated_stamina_cost(&self, _req: &LimbCallRequest) -> f32 {
        0.5
    }

    fn risk_level(&self, req: &LimbCallRequest) -> LimbRiskLevel {
        let args = extract_args(&req.args);
        if Self::is_destructive_command(&req.tool_name, &args) {
            LimbRiskLevel::Destructive
        } else if req.tool_name == "osascript" || req.tool_name.starts_with("shortcut:") {
            LimbRiskLevel::Elevated
        } else {
            LimbRiskLevel::Safe
        }
    }

    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        let start = std::time::Instant::now();
        let args = extract_args(&req.args);
        let cwd = req
            .args
            .get("cwd")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);

        let (program, final_args) = if let Some(shortcut_name) = req.tool_name.strip_prefix("shortcut:") {
            (
                "shortcuts".to_string(),
                vec!["run".to_string(), shortcut_name.replace('_', " ")],
            )
        } else {
            let bin = self
                .memory
                .get_tool_by_name(&req.tool_name)?
                .map(|r| r.active_artifact_path)
                .unwrap_or_else(|| req.tool_name.clone());
            (bin, args)
        };

        let mut cmd = Command::new(&program);
        cmd.args(&final_args);
        if let Some(dir) = cwd {
            if dir.exists() {
                cmd.current_dir(dir);
            }
        }

        let output = cmd
            .output()
            .await
            .with_context(|| format!("execute native CLI `{program}`"))?;

        let duration_ms = start.elapsed().as_millis() as u64;
        let success = output.status.success();
        let _ = self.memory.record_tool_call(&req.tool_name, success, duration_ms);

        Ok(LimbCallResult {
            limb_name: self.limb_id().to_string(),
            tool_name: req.tool_name,
            success,
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
            stamina_cost: 0.5,
            duration_ms,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }
}

fn extract_args(val: &serde_json::Value) -> Vec<String> {
    val.get("args")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn resolve_in_path(binary: &str) -> Option<PathBuf> {
    let enriched = crate::terminal::TerminalLimb::enriched_path();
    for dir in std::env::split_paths(&enriched) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

async fn probe_version_hint(bin: &PathBuf) -> String {
    if let Ok(Ok(out)) = tokio::time::timeout(
        std::time::Duration::from_millis(800),
        Command::new(bin).arg("--version").output(),
    )
    .await
    {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(64)
                .collect();
        }
    }
    String::new()
}
