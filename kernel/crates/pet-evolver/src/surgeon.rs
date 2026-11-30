use anyhow::{Context, Result};
use async_trait::async_trait;
use pet_guard::run_in_sandbox;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurgeonOutcome {
    pub surgeon_id: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

/// Pluggable external Coding Agent surgeon interface (agy, Claude Code, Codex, or Mock).
#[async_trait]
pub trait CodingSurgeon: Send + Sync {
    fn id(&self) -> &'static str;
    async fn operate(
        &self,
        worktree_dir: &Path,
        brief_path: &Path,
        crucible_profile: &str,
        extra_env: &[(String, String)],
    ) -> Result<SurgeonOutcome>;
}

/// Primary external surgeon adapter calling local `agy` CLI inside the Crucible E-Core sandbox.
pub struct AgySurgeon;

#[async_trait]
impl CodingSurgeon for AgySurgeon {
    fn id(&self) -> &'static str {
        "agy"
    }

    async fn operate(
        &self,
        worktree_dir: &Path,
        brief_path: &Path,
        crucible_profile: &str,
        extra_env: &[(String, String)],
    ) -> Result<SurgeonOutcome> {
        let prompt = format!(
            "Read {} thoroughly and execute the requested Ring 1 surgery. Never modify any Ring 0 files (pet-stem, pet-spine, pet-guard, tests/golden_replays). Run the verification commands before finishing.",
            brief_path.display()
        );
        let args = vec![
            "-p".to_string(),
            prompt,
            "--mode".to_string(),
            "accept-edits".to_string(),
            "--output-format".to_string(),
            "text".to_string(),
        ];
        let out = run_in_sandbox(
            crucible_profile,
            "agy",
            &args,
            worktree_dir,
            extra_env,
            true,
        )
        .await
        .context("invoke agy surgeon inside Crucible sandbox")?;

        Ok(SurgeonOutcome {
            surgeon_id: self.id().to_string(),
            exit_code: out.exit_code,
            stdout: out.stdout,
            stderr: out.stderr,
            duration_ms: out.duration_ms,
        })
    }
}

pub struct ClaudeCodeSurgeon;

#[async_trait]
impl CodingSurgeon for ClaudeCodeSurgeon {
    fn id(&self) -> &'static str {
        "claude-code"
    }

    async fn operate(
        &self,
        worktree_dir: &Path,
        brief_path: &Path,
        crucible_profile: &str,
        extra_env: &[(String, String)],
    ) -> Result<SurgeonOutcome> {
        let prompt = format!(
            "Read {} and implement the Ring 1 surgical fix strictly respecting Ring 0 immutability.",
            brief_path.display()
        );
        let args = vec!["-p".to_string(), prompt];
        let out = run_in_sandbox(
            crucible_profile,
            "claude",
            &args,
            worktree_dir,
            extra_env,
            true,
        )
        .await?;
        Ok(SurgeonOutcome {
            surgeon_id: self.id().to_string(),
            exit_code: out.exit_code,
            stdout: out.stdout,
            stderr: out.stderr,
            duration_ms: out.duration_ms,
        })
    }
}

pub struct CodexSurgeon;

#[async_trait]
impl CodingSurgeon for CodexSurgeon {
    fn id(&self) -> &'static str {
        "codex"
    }

    async fn operate(
        &self,
        worktree_dir: &Path,
        brief_path: &Path,
        crucible_profile: &str,
        extra_env: &[(String, String)],
    ) -> Result<SurgeonOutcome> {
        let prompt = format!(
            "Read {} and apply the requested Ring 1 fix without touching Ring 0 crates.",
            brief_path.display()
        );
        let args = vec!["exec".to_string(), prompt];
        let out = run_in_sandbox(
            crucible_profile,
            "codex",
            &args,
            worktree_dir,
            extra_env,
            true,
        )
        .await?;
        Ok(SurgeonOutcome {
            surgeon_id: self.id().to_string(),
            exit_code: out.exit_code,
            stdout: out.stdout,
            stderr: out.stderr,
            duration_ms: out.duration_ms,
        })
    }
}

pub fn surgeon_by_name(name: &str) -> Box<dyn CodingSurgeon> {
    match name {
        "claude-code" | "claude" => Box::new(ClaudeCodeSurgeon),
        "codex" => Box::new(CodexSurgeon),
        _ => Box::new(AgySurgeon),
    }
}
