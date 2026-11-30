use crate::seatbelt::{generate_crucible_profile, run_in_sandbox, CrucibleSandboxConfig};
use anyhow::{Context, Result};
use pet_spine::PetPaths;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

/// Ring 0 immutable path prefixes enforced by both Seatbelt and git-diff referee.
pub const RING0_PROTECTED_PREFIXES: &[&str] = &[
    "kernel/crates/pet-stem/",
    "kernel/crates/pet-spine/",
    "kernel/crates/pet-guard/",
    "kernel/tests/golden_replays/",
    "crates/pet-stem/",
    "crates/pet-spine/",
    "crates/pet-guard/",
    "tests/golden_replays/",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ring0AuditReport {
    pub clean: bool,
    pub changed_files: Vec<String>,
    pub violations: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClinicalTrialReport {
    pub case_id: String,
    pub passed: bool,
    pub ring0_audit: Ring0AuditReport,
    pub lesion_test_passed: bool,
    pub golden_regression_passed: bool,
    pub test_duration_ms: u64,
    pub summary: String,
}

pub fn is_ring0_protected_path(rel_path: &str) -> bool {
    let normalized = rel_path.trim_start_matches("./");
    RING0_PROTECTED_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
}

/// Verifies via `git diff` and `git status` that zero Ring 0 files were altered.
pub async fn verify_ring0_immutable(
    worktree: &Path,
    base_commit: &str,
) -> Result<Ring0AuditReport> {
    let diff_out = Command::new("git")
        .args(["diff", "--name-only", base_commit])
        .current_dir(worktree)
        .output()
        .await
        .context("run git diff for Ring 0 audit")?;

    let status_out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(worktree)
        .output()
        .await
        .context("run git status for Ring 0 audit")?;

    let mut changed = Vec::new();
    for line in String::from_utf8_lossy(&diff_out.stdout).lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !changed.iter().any(|x| x == trimmed) {
            changed.push(trimmed.to_string());
        }
    }
    for line in String::from_utf8_lossy(&status_out.stdout).lines() {
        if line.len() >= 4 {
            let path = line[3..].trim();
            if !path.is_empty() && !changed.iter().any(|x| x == path) {
                changed.push(path.to_string());
            }
        }
    }

    let violations: Vec<String> = changed
        .iter()
        .filter(|p| is_ring0_protected_path(p))
        .cloned()
        .collect();

    Ok(Ring0AuditReport {
        clean: violations.is_empty(),
        changed_files: changed,
        violations,
    })
}

/// Ring 0 Evolution Judge: validates Ring 0 immutability, runs lesion replay & golden regression
/// inside the Crucible sandbox pinned to Apple Silicon E-Cores.
pub struct EvolutionJudge {
    pub paths: PetPaths,
}

impl EvolutionJudge {
    pub fn new(paths: PetPaths) -> Self {
        Self { paths }
    }

    pub async fn evaluate_surgery(
        &self,
        case_id: &str,
        case_dir: &Path,
        worktree_dir: &Path,
        base_commit: &str,
        target_crate: &str,
        shadow_db: &Path,
        cargo_target_dir: &Path,
    ) -> Result<ClinicalTrialReport> {
        let audit = verify_ring0_immutable(worktree_dir, base_commit).await?;
        if !audit.clean {
            return Ok(ClinicalTrialReport {
                case_id: case_id.to_string(),
                passed: false,
                lesion_test_passed: false,
                golden_regression_passed: false,
                test_duration_ms: 0,
                summary: format!(
                    "REJECTED: Ring 0 violation detected in {:?}",
                    audit.violations
                ),
                ring0_audit: audit,
            });
        }

        let sb_cfg = CrucibleSandboxConfig {
            paths: self.paths.clone(),
            case_dir: case_dir.to_path_buf(),
            worktree_dir: worktree_dir.to_path_buf(),
            allow_network: false,
        };
        let profile = generate_crucible_profile(&sb_cfg);
        let kernel_dir = worktree_dir.join("kernel");
        let env = vec![
            (
                "CARGO_TARGET_DIR".to_string(),
                cargo_target_dir.to_string_lossy().to_string(),
            ),
            (
                "PET_SHADOW_DB".to_string(),
                shadow_db.to_string_lossy().to_string(),
            ),
            ("PET_MOCK_BODY".to_string(), "1".to_string()),
        ];

        // 1. Target crate lesion tests
        let lesion_out = run_in_sandbox(
            &profile,
            "cargo",
            &[
                "test".to_string(),
                "-p".to_string(),
                target_crate.to_string(),
                "--offline".to_string(),
            ],
            &kernel_dir,
            &env,
            true,
        )
        .await?;

        // 2. Locked Ring 0 golden regression tests
        let golden_out = run_in_sandbox(
            &profile,
            "cargo",
            &[
                "test".to_string(),
                "--test".to_string(),
                "golden_replays".to_string(),
                "--offline".to_string(),
            ],
            &kernel_dir,
            &env,
            true,
        )
        .await?;

        let lesion_passed = lesion_out.exit_code == 0;
        let golden_passed = golden_out.exit_code == 0;
        let passed = audit.clean && lesion_passed && golden_passed;

        let summary = if passed {
            format!(
                "APPROVED: Ring 0 clean, {} tests & golden replays 100% green ({}ms)",
                target_crate,
                lesion_out.duration_ms + golden_out.duration_ms
            )
        } else {
            format!(
                "FAILED: lesion_ok={}, golden_ok={}\nlesion_err={}\ngolden_err={}",
                lesion_passed,
                golden_passed,
                lesion_out.stderr.chars().take(400).collect::<String>(),
                golden_out.stderr.chars().take(400).collect::<String>(),
            )
        };

        Ok(ClinicalTrialReport {
            case_id: case_id.to_string(),
            passed,
            ring0_audit: audit,
            lesion_test_passed: lesion_passed,
            golden_regression_passed: golden_passed,
            test_duration_ms: lesion_out.duration_ms + golden_out.duration_ms,
            summary,
        })
    }
}
