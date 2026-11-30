use crate::surgeon::{surgeon_by_name, CodingSurgeon};
use anyhow::{bail, Context, Result};
use pet_guard::{
    apfs_clone, generate_crucible_profile, ClinicalTrialReport, CrucibleSandboxConfig,
    EvolutionJudge, RING0_PROTECTED_PREFIXES,
};
use pet_memory::{EvolutionCaseRecord, EvolvableToolRecord, MemoryStore};
use pet_spine::{BodyBridge, EvolutionMode, KernelMessage, PainKind, PetPaths};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::process::Command;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LesionCaseFile {
    pub case_id: String,
    pub target_crate: String,
    pub pain_kind: PainKind,
    pub context_dump: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurgeryRoom {
    pub case_id: String,
    pub case_dir: PathBuf,
    pub worktree_dir: PathBuf,
    pub shadow_db: PathBuf,
    pub shadow_target_dir: PathBuf,
    pub brief_path: PathBuf,
    pub base_commit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvolutionOutcome {
    pub case_id: String,
    pub approved_for_hotswap: bool,
    pub next_binary_path: Option<PathBuf>,
    pub trial_report: ClinicalTrialReport,
    pub diff_preview: String,
}

/// Ring 1 Self-Evolution Organ orchestrating the 5-step Crucible surgery loop.
pub struct EvolutionEngine {
    paths: PetPaths,
    memory: MemoryStore,
    body: Arc<dyn BodyBridge>,
    repo_root: PathBuf,
    surgeon_name: String,
    evolution_mode: EvolutionMode,
}

impl EvolutionEngine {
    pub fn new(
        paths: PetPaths,
        memory: MemoryStore,
        body: Arc<dyn BodyBridge>,
        repo_root: PathBuf,
        surgeon_name: String,
        evolution_mode: EvolutionMode,
    ) -> Self {
        Self {
            paths,
            memory,
            body,
            repo_root,
            surgeon_name,
            evolution_mode,
        }
    }

    pub fn set_evolution_mode(&mut self, mode: EvolutionMode) {
        self.evolution_mode = mode;
    }

    /// Step 1 & 2a: Packages `case_{id}.json`, APFS zero-copy clones live `memory.db` and `target/`,
    /// creates an isolated parallel git worktree, and generates `SURGERY_BRIEF.md`.
    pub async fn prepare_surgery_room(
        &self,
        pain_kind: PainKind,
        target_crate: &str,
        context_dump: &str,
    ) -> Result<SurgeryRoom> {
        let case_id = format!("evo-{}", &Uuid::new_v4().to_string()[..8]);
        let case_dir = self.paths.crucible_cases_dir().join(&case_id);
        std::fs::create_dir_all(&case_dir)?;

        // Record lesion case JSON
        let lesion = LesionCaseFile {
            case_id: case_id.clone(),
            target_crate: target_crate.to_string(),
            pain_kind: pain_kind.clone(),
            context_dump: context_dump.to_string(),
            created_at: chrono::Utc::now().timestamp(),
        };
        let case_json_path = case_dir.join(format!("case_{case_id}.json"));
        std::fs::write(&case_json_path, serde_json::to_string_pretty(&lesion)?)?;

        // APFS zero-copy clone of live memory.db into shadow DB
        let shadow_db = case_dir.join("shadow_memory.db");
        if self.paths.memory_db().exists() {
            let method = apfs_clone(&self.paths.memory_db(), &shadow_db)?;
            tracing::info!(case_id = %case_id, ?method, "cloned live memory.db into Crucible shadow");
        } else {
            let _ = MemoryStore::open(&shadow_db)?;
        }

        // APFS zero-copy clone of pre-warmed Cargo target/ directory (solves Rust cold compile!)
        let shadow_target_dir = case_dir.join("target");
        let host_target = self.repo_root.join("kernel/target");
        if host_target.exists() {
            let method = apfs_clone(&host_target, &shadow_target_dir)?;
            tracing::info!(case_id = %case_id, ?method, "cloned Cargo target/ cache into Crucible");
        } else {
            std::fs::create_dir_all(&shadow_target_dir)?;
        }

        // Resolve current HEAD commit
        let head_out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.repo_root)
            .output()
            .await
            .context("resolve git HEAD in repo_root")?;
        if !head_out.status.success() {
            bail!(
                "repo_root `{}` is not a git repository with a commit yet",
                self.repo_root.display()
            );
        }
        let base_commit = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

        // Create parallel git worktree inside Crucible
        let worktree_dir = case_dir.join("worktree");
        let branch_name = format!("evolve/{case_id}");
        let wt_out = Command::new("git")
            .args([
                "worktree",
                "add",
                "-b",
                &branch_name,
                worktree_dir.to_string_lossy().as_ref(),
                &base_commit,
            ])
            .current_dir(&self.repo_root)
            .output()
            .await
            .context("create Crucible git worktree")?;
        if !wt_out.status.success() {
            bail!(
                "git worktree add failed: {}",
                String::from_utf8_lossy(&wt_out.stderr)
            );
        }

        // Generate SURGERY_BRIEF.md
        let brief_path = case_dir.join("SURGERY_BRIEF.md");
        let ring0_list = RING0_PROTECTED_PREFIXES
            .iter()
            .map(|p| format!("- `{p}`"))
            .collect::<Vec<_>>()
            .join("\n");

        let brief = format!(
            r#"# Cyber-Pet Crucible Surgery Brief (`{case_id}`)

## 1. Lesion Summary
- **Case ID**: `{case_id}`
- **Pain Signal**: `{pain_kind:?}`
- **Target Ring 1 Crate**: `kernel/crates/{target_crate}`
- **Lesion Artifact**: `{}`
- **Shadow Memory DB**: `{}`

## 2. Diagnostic Context
```text
{context_dump}
```

## 3. Immutable Ring 0 Constitution (KERNEL-LOCKED READ-ONLY)
You MUST NOT modify, delete, or add any files under:
{ring0_list}

Any diff touching Ring 0 will cause immediate rejection by `pet-guard::EvolutionJudge`.

## 4. Acceptance Criteria & Verification Commands
Run inside `kernel/` with `CARGO_TARGET_DIR={}`:
1. `cargo test -p {target_crate} --offline` (add a regression test proving this lesion is fixed)
2. `cargo test --test golden_replays --offline` (100% pass rate required; zero regressions)
"#,
            case_json_path.display(),
            shadow_db.display(),
            shadow_target_dir.display(),
        );
        std::fs::write(&brief_path, brief)?;

        self.memory.upsert_evolution_case(&EvolutionCaseRecord {
            case_id: case_id.clone(),
            target_crate: target_crate.to_string(),
            pain_kind: format!("{pain_kind:?}"),
            surgeon_agent: self.surgeon_name.clone(),
            git_commit_before: base_commit.clone(),
            git_commit_after: None,
            status: "in_crucible".to_string(),
            trial_report_json: None,
            created_at: chrono::Utc::now().timestamp(),
        })?;

        let _ = self
            .body
            .emit(KernelMessage::EvolutionStatus {
                case_id: case_id.clone(),
                stage: "prepared".to_string(),
                target_crate: target_crate.to_string(),
                message: format!("已在 Crucible 沙箱开辟无菌手术室 ({case_id})"),
            })
            .await;

        Ok(SurgeryRoom {
            case_id,
            case_dir,
            worktree_dir,
            shadow_db,
            shadow_target_dir,
            brief_path,
            base_commit,
        })
    }

    /// Executes the full 5-step clinical surgery loop using the configured external Coding Agent (`agy`).
    pub async fn run_clinical_surgery(
        &self,
        pain_kind: PainKind,
        target_crate: &str,
        context_dump: &str,
    ) -> Result<EvolutionOutcome> {
        let surgeon = surgeon_by_name(&self.surgeon_name);
        self.run_clinical_surgery_with_surgeon(pain_kind, target_crate, context_dump, surgeon.as_ref())
            .await
    }

    pub async fn run_clinical_surgery_with_surgeon(
        &self,
        pain_kind: PainKind,
        target_crate: &str,
        context_dump: &str,
        surgeon: &dyn CodingSurgeon,
    ) -> Result<EvolutionOutcome> {
        let room = self
            .prepare_surgery_room(pain_kind.clone(), target_crate, context_dump)
            .await?;

        let _ = self
            .body
            .emit(KernelMessage::EvolutionStatus {
                case_id: room.case_id.clone(),
                stage: "operating".to_string(),
                target_crate: target_crate.to_string(),
                message: format!("正在呼叫外科医生 `{}` 对 `{target_crate}` 实施重构...", surgeon.id()),
            })
            .await;

        let sb_cfg = CrucibleSandboxConfig {
            paths: self.paths.clone(),
            case_dir: room.case_dir.clone(),
            worktree_dir: room.worktree_dir.clone(),
            allow_network: true, // Coding Agent needs LLM API access, while host files & Ring 0 stay locked
        };
        let profile = generate_crucible_profile(&sb_cfg);
        let env = vec![
            (
                "CARGO_TARGET_DIR".to_string(),
                room.shadow_target_dir.to_string_lossy().to_string(),
            ),
            (
                "PET_SHADOW_DB".to_string(),
                room.shadow_db.to_string_lossy().to_string(),
            ),
            ("PET_MOCK_BODY".to_string(), "1".to_string()),
        ];

        let op_res = surgeon
            .operate(&room.worktree_dir, &room.brief_path, &profile, &env)
            .await?;
        tracing::info!(
            case_id = %room.case_id,
            surgeon = %op_res.surgeon_id,
            exit = op_res.exit_code,
            "surgeon finished operation"
        );

        // Step 3: Ring 0 Judge evaluation
        let _ = self
            .body
            .emit(KernelMessage::EvolutionStatus {
                case_id: room.case_id.clone(),
                stage: "evaluating".to_string(),
                target_crate: target_crate.to_string(),
                message: "Ring 0 裁判正在执行 Ring 0 禁区校验与黄金回归测试...".to_string(),
            })
            .await;

        let judge = EvolutionJudge::new(self.paths.clone());
        let trial = judge
            .evaluate_surgery(
                &room.case_id,
                &room.case_dir,
                &room.worktree_dir,
                &room.base_commit,
                target_crate,
                &room.shadow_db,
                &room.shadow_target_dir,
            )
            .await?;

        let diff_out = Command::new("git")
            .args(["diff", "--stat", &room.base_commit])
            .current_dir(&room.worktree_dir)
            .output()
            .await?;
        let diff_preview = String::from_utf8_lossy(&diff_out.stdout).to_string();

        if !trial.passed {
            self.memory.upsert_evolution_case(&EvolutionCaseRecord {
                case_id: room.case_id.clone(),
                target_crate: target_crate.to_string(),
                pain_kind: format!("{pain_kind:?}"),
                surgeon_agent: surgeon.id().to_string(),
                git_commit_before: room.base_commit.clone(),
                git_commit_after: None,
                status: "rejected".to_string(),
                trial_report_json: Some(serde_json::to_string(&trial)?),
                created_at: chrono::Utc::now().timestamp(),
            })?;
            return Ok(EvolutionOutcome {
                case_id: room.case_id,
                approved_for_hotswap: false,
                next_binary_path: None,
                trial_report: trial,
                diff_preview,
            });
        }

        // Step 4: Compile next-generation pet-kernel binary
        let build_out = Command::new("cargo")
            .args(["build", "--release", "--bin", "pet-kernel", "--offline"])
            .current_dir(room.worktree_dir.join("kernel"))
            .env("CARGO_TARGET_DIR", &room.shadow_target_dir)
            .output()
            .await
            .context("compile next-generation pet-kernel")?;

        let next_bin = if build_out.status.success() {
            Some(room.shadow_target_dir.join("release/pet-kernel"))
        } else {
            None
        };

        // Conservative vs Autonomous approval gate
        let approved = match self.evolution_mode {
            EvolutionMode::Autonomous => next_bin.is_some(),
            EvolutionMode::Conservative => {
                if next_bin.is_some() {
                    self.body
                        .request_sign_off(
                            "evolution_hotswap",
                            &format!("基因进化验收签字单 ({})", room.case_id),
                            &format!(
                                "目标器官: `{target_crate}`\n外科医生: `{}`\n验收结论: {}",
                                surgeon.id(),
                                trial.summary
                            ),
                            Some(diff_preview.clone()),
                            "medium",
                        )
                        .await?
                } else {
                    false
                }
            }
        };

        self.memory.upsert_evolution_case(&EvolutionCaseRecord {
            case_id: room.case_id.clone(),
            target_crate: target_crate.to_string(),
            pain_kind: format!("{pain_kind:?}"),
            surgeon_agent: surgeon.id().to_string(),
            git_commit_before: room.base_commit,
            git_commit_after: None,
            status: if approved { "observing" } else { "awaiting_approval" }.to_string(),
            trial_report_json: Some(serde_json::to_string(&trial)?),
            created_at: chrono::Utc::now().timestamp(),
        })?;

        Ok(EvolutionOutcome {
            case_id: room.case_id,
            approved_for_hotswap: approved,
            next_binary_path: next_bin,
            trial_report: trial,
            diff_preview,
        })
    }

    /// Creates an Organ Promotion Proposal for a battle-tested Ring 2 `.wasm` tool to be
    /// promoted into a permanent Ring 1 native organ inside `pet-limbs`.
    pub fn draft_organ_promotion_proposal(&self, tool: &EvolvableToolRecord) -> String {
        format!(
            "Organ Promotion Proposal for `{}` (tier={}, calls={}, success_rate={:.1}%, avg_ms={}): \
             Internalize `{}` from ~/.pet/workbench/tools/ into Ring 1 `pet-limbs` as a native capability.",
            tool.name,
            tool.active_tier,
            tool.call_count,
            if tool.call_count > 0 {
                (tool.success_count as f64 / tool.call_count as f64) * 100.0
            } else {
                0.0
            },
            tool.avg_latency_ms,
            tool.active_artifact_path
        )
    }

    pub fn mark_case_rolled_back(&self, case_id: &str, reason: &str) -> Result<()> {
        let cases = self.memory.list_evolution_cases(50)?;
        if let Some(mut c) = cases.into_iter().find(|c| c.case_id == case_id) {
            c.status = "rolled_back".to_string();
            c.trial_report_json = Some(
                serde_json::json!({ "rolled_back_reason": reason }).to_string(),
            );
            self.memory.upsert_evolution_case(&c)?;
        }
        Ok(())
    }

    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }
}
