use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use pet_spine::{LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::Command;

const DESTRUCTIVE_SHELL_PATTERNS: &[&str] = &[
    "rm -rf",
    "rm -fr",
    "rm -r ",
    "sudo ",
    "mkfs",
    "dd if=",
    "diskutil erase",
    "diskutil partition",
    "git push --force",
    "git push -f",
    "git reset --hard",
    "git clean -fd",
    "chmod -r 777",
    "chown -r ",
    "shutdown",
    "reboot",
    "halt",
    "killall ",
    "pkill -9",
    "launchctl unload",
    "launchctl remove",
    "crontab -r",
    "> /dev/",
    ":(){",
];

const RING0_SENSITIVE_PATHS: &[&str] = &[
    "crates/pet-stem/",
    "crates/pet-spine/",
    "crates/pet-guard/",
    "tests/golden_replays/",
];

const MAX_OUTPUT_BYTES: usize = 24 * 1024;

/// Dedicated macOS Terminal & Login-Shell Limb:
/// - `terminal_exec`: Runs commands in the user's real `/bin/zsh -lc` environment with enriched PATH
///   (so `~/.npm-global/bin/codex`, `~/.local/bin/claude`, `~/.local/bin/grok`, `/opt/homebrew/bin/gh`, etc. work even when launched from Finder).
/// - `terminal_app_run`: Opens / drives macOS `Terminal.app` (or `iTerm`) visibly via AppleScript so interactive CLIs/TUIs can be watched & joined by the user.
/// - `terminal_app_read`: Reads the live scrollback contents and running processes of open `Terminal.app` windows/tabs.
/// - `terminal_app_send_ctrl_c`: Sends Ctrl-C to the front `Terminal.app` window when requested.
pub struct TerminalLimb;

impl TerminalLimb {
    pub fn new() -> Self {
        Self
    }

    /// Builds a macOS user PATH that includes Homebrew, npm-global, cargo, and ~/.local/bin
    /// even when the parent `.app` bundle was launched by LaunchServices with minimal PATH.
    pub fn enriched_path() -> String {
        let home = std::env::var("HOME").unwrap_or_default();
        let current = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into());
        let mut dirs: Vec<String> = Vec::new();
        let extras = [
            format!("{home}/.local/bin"),
            format!("{home}/.npm-global/bin"),
            format!("{home}/.cargo/bin"),
            "/opt/homebrew/bin".to_string(),
            "/opt/homebrew/sbin".to_string(),
            "/usr/local/bin".to_string(),
        ];
        for d in extras {
            if !d.is_empty() && !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        for d in current.split(':').filter(|s| !s.is_empty()) {
            let s = d.to_string();
            if !dirs.contains(&s) {
                dirs.push(s);
            }
        }
        dirs.join(":")
    }

    /// Classifies whether a shell command requires host Sign-Off Slip confirmation.
    pub fn is_destructive_shell_command(command: &str) -> bool {
        let normalized = command.trim().to_lowercase();
        if normalized.is_empty() {
            return false;
        }
        if DESTRUCTIVE_SHELL_PATTERNS
            .iter()
            .any(|pat| normalized.contains(pat))
        {
            return true;
        }
        // Catch `rm` with recursive or force flags even if separated (e.g. `rm -f -r /foo`)
        for segment in normalized.split(|c| matches!(c, ';' | '&' | '|' | '\n')) {
            let tokens: Vec<&str> = segment.split_whitespace().collect();
            if tokens.first().copied() == Some("rm")
                && tokens
                    .iter()
                    .skip(1)
                    .any(|t| t.starts_with('-') && (t.contains('r') || t.contains('f')))
            {
                return true;
            }
        }
        // Guard Ring 0 protected kernel paths against write/delete redirections
        let looks_like_write = normalized.contains('>')
            || normalized.contains("sed -i")
            || normalized.contains("mv ")
            || normalized.contains("rm ")
            || normalized.contains("tee ");
        if looks_like_write
            && RING0_SENSITIVE_PATHS
                .iter()
                .any(|p| normalized.contains(p))
        {
            return true;
        }
        false
    }

    fn resolve_cwd(raw: Option<&str>) -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some("~") => PathBuf::from(home),
            Some(s) if s.starts_with("~/") => PathBuf::from(home).join(&s[2..]),
            Some(s) => {
                let p = PathBuf::from(s);
                if p.is_dir() {
                    p
                } else {
                    PathBuf::from(home)
                }
            }
            None => PathBuf::from(home),
        }
    }

    async fn run_terminal_exec(&self, req: &LimbCallRequest) -> Result<LimbCallResult> {
        let start = Instant::now();
        let command = req
            .args
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("terminal_exec requires non-empty `command`")?;
        let cwd = Self::resolve_cwd(req.args.get("cwd").and_then(|v| v.as_str()));
        let timeout_secs = req
            .args
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(75)
            .clamp(5, 180);

        let enriched_path = Self::enriched_path();
        let child = Command::new("/bin/zsh")
            .args(["-lc", command])
            .current_dir(&cwd)
            .env("PATH", &enriched_path)
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("spawn /bin/zsh -lc `{command}`"))?;

        let output = match tokio::time::timeout(
            Duration::from_secs(timeout_secs),
            child.wait_with_output(),
        )
        .await
        {
            Ok(res) => res.context("collect terminal_exec output")?,
            Err(_) => {
                let duration_ms = start.elapsed().as_millis() as u64;
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name.clone(),
                    success: false,
                    stdout: String::new(),
                    stderr: format!(
                        "Command timed out after {timeout_secs}s (Tip: for interactive TUIs or long-running servers, use `terminal_app_run` to launch them in a visible Terminal.app window)."
                    ),
                    stamina_cost: 0.8,
                    duration_ms,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }
        };

        let duration_ms = start.elapsed().as_millis() as u64;
        let stdout = clamp_output(&String::from_utf8_lossy(&output.stdout));
        let stderr = clamp_output(&String::from_utf8_lossy(&output.stderr));
        let success = output.status.success();

        Ok(LimbCallResult {
            limb_name: self.limb_id().to_string(),
            tool_name: req.tool_name.clone(),
            success,
            stdout,
            stderr,
            stamina_cost: 0.8,
            duration_ms,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }

    async fn run_terminal_app(&self, req: &LimbCallRequest) -> Result<LimbCallResult> {
        let start = Instant::now();
        let command = req
            .args
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let cwd = Self::resolve_cwd(req.args.get("cwd").and_then(|v| v.as_str()));
        let new_window = req
            .args
            .get("new_window")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let activate = req
            .args
            .get("activate")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let full_cmd = if command.is_empty() {
            format!("cd {}", shell_single_quote(&cwd.to_string_lossy()))
        } else {
            format!(
                "cd {} && {}",
                shell_single_quote(&cwd.to_string_lossy()),
                command
            )
        };
        let escaped = applescript_escape(&full_cmd);
        let activate_line = if activate { "activate\n" } else { "" };
        let script = if new_window {
            format!(
                r#"tell application "Terminal"
{activate_line}do script "{escaped}"
return "opened_new_window:" & (count of windows)
end tell"#
            )
        } else {
            format!(
                r#"tell application "Terminal"
{activate_line}if (count of windows) > 0 then
    do script "{escaped}" in front window
    return "sent_to_front_window"
else
    do script "{escaped}"
    return "opened_new_window:1"
end if
end tell"#
            )
        };

        let out = tokio::time::timeout(
            Duration::from_secs(12),
            Command::new("osascript").args(["-e", &script]).output(),
        )
        .await
        .context("Terminal.app AppleScript timed out")?
        .context("run osascript for Terminal.app")?;

        let duration_ms = start.elapsed().as_millis() as u64;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();

        Ok(LimbCallResult {
            limb_name: self.limb_id().to_string(),
            tool_name: req.tool_name.clone(),
            success: out.status.success(),
            stdout: if stdout.is_empty() {
                format!("Launched in Terminal.app: {full_cmd}")
            } else {
                format!("{stdout} | cmd={full_cmd}")
            },
            stderr,
            stamina_cost: 0.7,
            duration_ms,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }

    async fn read_terminal_app(&self, req: &LimbCallRequest) -> Result<LimbCallResult> {
        let start = Instant::now();
        let window_index = req
            .args
            .get("window_index")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1);
        let tail_lines = req
            .args
            .get("tail_lines")
            .and_then(|v| v.as_u64())
            .unwrap_or(80)
            .clamp(10, 200) as usize;

        let script = format!(
            r#"tell application "Terminal"
if (count of windows) = 0 then
    return "NO_OPEN_WINDOWS"
end if
set winCount to count of windows
set targetIdx to {window_index}
if targetIdx > winCount then set targetIdx to 1
set w to window targetIdx
set t to selected tab of w
set titleText to name of w
set busyFlag to busy of t
set procList to ""
try
    set procList to (processes of t) as string
end try
set bufText to contents of t
return "WINDOWS=" & winCount & linefeed & "TITLE=" & titleText & linefeed & "BUSY=" & busyFlag & linefeed & "PROCESSES=" & procList & linefeed & "---CONTENT---" & linefeed & bufText
end tell"#
        );

        let out = tokio::time::timeout(
            Duration::from_secs(10),
            Command::new("osascript").args(["-e", &script]).output(),
        )
        .await
        .context("Terminal.app read AppleScript timed out")?
        .context("run osascript to read Terminal.app")?;

        let duration_ms = start.elapsed().as_millis() as u64;
        let raw = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();

        let formatted = if let Some((header, body)) = raw.split_once("---CONTENT---\n") {
            let lines: Vec<&str> = body.lines().collect();
            let start_idx = lines.len().saturating_sub(tail_lines);
            let tail = lines[start_idx..].join("\n");
            clamp_output(&format!("{header}---TAIL ({tail_lines} lines)---\n{tail}"))
        } else {
            clamp_output(raw.trim())
        };

        Ok(LimbCallResult {
            limb_name: self.limb_id().to_string(),
            tool_name: req.tool_name.clone(),
            success: out.status.success(),
            stdout: formatted,
            stderr,
            stamina_cost: 0.4,
            duration_ms,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }

    async fn send_ctrl_c_terminal_app(&self, req: &LimbCallRequest) -> Result<LimbCallResult> {
        let start = Instant::now();
        let script = r#"tell application "Terminal"
activate
end tell
tell application "System Events"
keystroke "c" using control down
end tell
return "sent_ctrl_c""#;
        let out = tokio::time::timeout(
            Duration::from_secs(8),
            Command::new("osascript").args(["-e", script]).output(),
        )
        .await
        .context("Terminal.app Ctrl-C AppleScript timed out")?
        .context("run osascript Ctrl-C")?;

        Ok(LimbCallResult {
            limb_name: self.limb_id().to_string(),
            tool_name: req.tool_name.clone(),
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).trim().to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            stamina_cost: 0.4,
            duration_ms: start.elapsed().as_millis() as u64,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }
}

impl Default for TerminalLimb {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl LimbCapability for TerminalLimb {
    fn limb_id(&self) -> &'static str {
        "terminal_limb"
    }

    fn estimated_stamina_cost(&self, req: &LimbCallRequest) -> f32 {
        match req.tool_name.as_str() {
            "terminal_app_read" => 0.4,
            _ => 0.8,
        }
    }

    fn risk_level(&self, req: &LimbCallRequest) -> LimbRiskLevel {
        match req.tool_name.as_str() {
            "terminal_app_read" => LimbRiskLevel::Safe,
            "terminal_exec" | "terminal_app_run" => {
                let cmd = req
                    .args
                    .get("command")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if Self::is_destructive_shell_command(cmd) {
                    LimbRiskLevel::Destructive
                } else {
                    LimbRiskLevel::Elevated
                }
            }
            "terminal_app_send_ctrl_c" => LimbRiskLevel::Elevated,
            _ => LimbRiskLevel::Elevated,
        }
    }

    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        match req.tool_name.as_str() {
            "terminal_exec" => self.run_terminal_exec(&req).await,
            "terminal_app_run" => self.run_terminal_app(&req).await,
            "terminal_app_read" => self.read_terminal_app(&req).await,
            "terminal_app_send_ctrl_c" => self.send_ctrl_c_terminal_app(&req).await,
            other => bail!("unknown terminal tool: {other}"),
        }
    }
}

fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn clamp_output(s: &str) -> String {
    if s.len() <= MAX_OUTPUT_BYTES {
        return s.to_string();
    }
    let head_budget = MAX_OUTPUT_BYTES / 3;
    let tail_budget = MAX_OUTPUT_BYTES - head_budget;
    let head: String = s.chars().take(head_budget / 2).collect();
    let tail_chars: Vec<char> = s.chars().collect();
    let tail: String = tail_chars[tail_chars.len().saturating_sub(tail_budget / 2)..]
        .iter()
        .collect();
    format!("{head}\n... [truncated middle of {} bytes] ...\n{tail}", s.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_destructive_and_safe_commands() {
        assert!(TerminalLimb::is_destructive_shell_command("rm -rf /tmp/foo"));
        assert!(TerminalLimb::is_destructive_shell_command("sudo brew upgrade"));
        assert!(TerminalLimb::is_destructive_shell_command("git push --force origin main"));
        assert!(TerminalLimb::is_destructive_shell_command("echo hi > crates/pet-guard/src/judge.rs"));
        assert!(!TerminalLimb::is_destructive_shell_command("ls -la && git status"));
        assert!(!TerminalLimb::is_destructive_shell_command("codex exec \"check my repo\""));
        assert!(!TerminalLimb::is_destructive_shell_command("claude -p \"hello\""));
    }

    #[tokio::test]
    async fn terminal_exec_runs_echo_cleanly() {
        let limb = TerminalLimb::new();
        let req = LimbCallRequest {
            tool_name: "terminal_exec".to_string(),
            args: serde_json::json!({ "command": "echo hello_dafeiyu_terminal" }),
            ticket: None,
        };
        let res = limb.execute(req).await.unwrap();
        assert!(res.success);
        assert!(res.stdout.contains("hello_dafeiyu_terminal"));
    }
}
