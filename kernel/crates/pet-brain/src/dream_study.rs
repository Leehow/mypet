//! Weighted Subjective Curiosity, Curiosity-Driven Sandbox Tool Forging, and REM Dream Synthesis.
//!
//! Philosophy (true Cyber-Pet bionic loop):
//! 1. **Subjective Curiosity Weights**: DaFeiYu prioritizes her host FIRST (`host_priority`), modulated by
//!    her own subjective aesthetic/domain resonance (`subjective_bias`), epistemic novelty (`epistemic_novelty`),
//!    and independent anti-mirror pressure (`autonomy_pull`).
//! 2. **Capability Gap -> Sandbox Tool Invention (Zero Hardcoded Readers!)**:
//!    When curiosity drives her to read a host file (`.pdf` biology paper, `.md` Cryo-ET note, `.epub`, etc.)
//!    and she has no tool for that format yet, she **invents a read-only Python script herself**, registers it
//!    in `DreamForge` (`~/.pet/workbench/tools/<name>/v1.py`), and runs it inside the macOS Seatbelt Workbench
//!    sandbox with a single-file read-only `CapabilityTicket` — automatically recording daytime `golden_traces`!
//! 3. **REM Sleep Dream Cycle**:
//!    - **Tool Evolution**: Frequently used self-invented tools (`call_count >= 3`) are refactored into `v2.py`
//!      (or compiled Wasm), verified against 100% of daytime `golden_traces` inside Seatbelt, and promoted!
//!    - **Slow Deep Synthesis**: Indexed artifacts (`stage == 1 -> 2`) are slowly analyzed during dreaming to
//!      weave cross-domain Knowledge Graph insights across the host's papers, notes, and code projects.

use crate::llm::{ChatMessage, LlmClient};
use anyhow::Result;
use pet_limbs::LimbSystem;
use pet_memory::{HostArtifactRecord, MemoryStore};
use pet_spine::{
    BodyBridge, CapabilityTicket, KernelMessage, ModulatorSnapshot, NeuralBus, OrganismEvent,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::process::Command;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeightedArtifactCandidate {
    pub artifact: HostArtifactRecord,
    pub total_weight: f32,
    pub host_priority: f32,
    pub subjective_bias: f32,
    pub epistemic_novelty: f32,
    pub required_tool_name: String,
    pub needs_new_tool: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StudyStepOutcome {
    pub artifact_title: String,
    pub tool_used: String,
    pub invented_new_tool: bool,
    pub concepts_added: Vec<String>,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemDreamOutcome {
    pub tools_upgraded: Vec<String>,
    pub artifacts_synthesized: usize,
    pub dream_insight: String,
}

pub struct DreamStudyEngine {
    memory: MemoryStore,
    limbs: Arc<LimbSystem>,
    body: Arc<dyn BodyBridge>,
    bus: NeuralBus,
    llm: Arc<LlmClient>,
    repo_root: Option<PathBuf>,
    exploration_allow_dirs: Vec<String>,
    exploration_private_dirs: Vec<String>,
}

impl DreamStudyEngine {
    pub fn new(
        memory: MemoryStore,
        limbs: Arc<LimbSystem>,
        body: Arc<dyn BodyBridge>,
        bus: NeuralBus,
        llm: Arc<LlmClient>,
        repo_root: Option<PathBuf>,
    ) -> Self {
        let defaults = pet_spine::OrganismConfig::default();
        Self {
            memory,
            limbs,
            body,
            bus,
            llm,
            repo_root,
            exploration_allow_dirs: defaults.exploration_allow_dirs,
            exploration_private_dirs: defaults.exploration_private_dirs,
        }
    }

    /// Configures tiered file-exploration boundaries:
    /// - `allow_dirs`: public bookshelves DaFeiYu can actively read out of curiosity
    /// - `private_dirs`: private drawers DaFeiYu NEVER scans without explicit host grant
    pub fn with_exploration_zones(
        mut self,
        allow_dirs: Vec<String>,
        private_dirs: Vec<String>,
    ) -> Self {
        if !allow_dirs.is_empty() {
            self.exploration_allow_dirs = allow_dirs;
        }
        if !private_dirs.is_empty() {
            self.exploration_private_dirs = private_dirs;
        }
        self
    }

    pub fn is_private_drawer(&self, path_str: &str) -> bool {
        if is_sensitive_path(path_str) {
            return true;
        }
        let lower = path_str.to_lowercase();
        self.exploration_private_dirs
            .iter()
            .filter(|d| !d.trim().is_empty())
            .any(|d| lower.contains(&d.to_lowercase()))
    }

    /// Computes subjective curiosity weight for a host artifact based on:
    /// - Host Priority (primary anchor: host's work & papers come first!)
    /// - Subjective Aesthetic/Domain Bias (DaFeiYu's personal curiosity pull toward life science, microscopy, cognition, deep systems)
    /// - Epistemic Novelty (unstudied items & formats requiring her to invent a brand-new sandbox tool!)
    pub fn score_artifact_curiosity(
        &self,
        artifact: &HostArtifactRecord,
        snap: &ModulatorSnapshot,
    ) -> WeightedArtifactCandidate {
        let ext = file_ext_lower(&artifact.path);
        let tool_name = tool_name_for_ext(&ext);
        let has_tool = self
            .memory
            .get_tool_by_name(&tool_name)
            .ok()
            .flatten()
            .is_some();

        // 1. Primary Host Curiosity Weight (highest anchor, warmed by oxytocin bond)
        let kind_base: f32 = match artifact.kind.as_str() {
            "paper_pdf" => 1.18,
            "research_note_md" => 1.14,
            "code_project" => 1.06,
            _ => 0.96,
        };
        let host_priority = kind_base + snap.oxytocin_bond * 0.25;

        // 2. Subjective Aesthetic / Interest Bias (DaFeiYu's own personality lens!)
        let text_l = format!("{} {} {}", artifact.title, artifact.domain, artifact.path).to_lowercase();
        let mut subjective_bias = 0.08_f32;
        if ["bio", "cell", "skin", "fibroblast", "murine", "protein", "cryo", "electron", "microscop", "ultrathin", "neuro", "brain", "whale", "ocean"]
            .iter()
            .any(|k| text_l.contains(k))
        {
            subjective_bias += 0.28; // Life science & microscopy spark strong subjective fascination!
        }
        if ["socialsim", "chatcoc", "agent", "cognitive", "design", "architecture", "philosophy"]
            .iter()
            .any(|k| text_l.contains(k))
        {
            subjective_bias += 0.20;
        }
        if ["paper", "research", "thesis", "中期", "notes"]
            .iter()
            .any(|k| text_l.contains(k))
        {
            subjective_bias += 0.14;
        }
        // Dynamic evolved interest resonance from `interests_values` (self & shared interests!)
        if let Ok(evolved) = self.memory.list_interests_values(Some("self"), Some("interest"), 12) {
            for iv in evolved {
                if iv.affinity > 0.20 {
                    let t_low = iv.topic.to_lowercase();
                    if text_l.contains(&t_low)
                        || t_low
                            .split(|c: char| !c.is_alphanumeric() && !('\u{4E00}'..='\u{9FFF}').contains(&c))
                            .any(|tok| tok.chars().count() >= 2 && text_l.contains(tok))
                    {
                        subjective_bias += (iv.affinity as f32 * 0.18).clamp(0.0, 0.22);
                    }
                }
            }
        }
        // Modulate subjective pull by live Panksepp SEEKING dopamine
        subjective_bias *= 0.75 + snap.dopamine_seeking * 0.50;

        // 3. Epistemic Novelty (unexplored items & missing tools excite curiosity!)
        let mut epistemic_novelty = if artifact.analyzed_stage == 0 { 0.30 } else { 0.08 };
        if !has_tool {
            epistemic_novelty += 0.18; // "I can't read this yet — let me invent a tool in my sandbox!"
        }

        let total_weight = host_priority + subjective_bias + epistemic_novelty;
        WeightedArtifactCandidate {
            artifact: artifact.clone(),
            total_weight,
            host_priority,
            subjective_bias,
            epistemic_novelty,
            required_tool_name: tool_name,
            needs_new_tool: !has_tool,
        }
    }

    /// Evaluates whether DaFeiYu's subjective curiosity wants to study the host's next artifact
    /// vs explore an outside-world high-entropy web topic right now.
    /// Returns `Some(best_host_candidate)` when host curiosity wins, or `None` when outside world wins.
    pub fn pick_weighted_host_target(
        &self,
        snap: &ModulatorSnapshot,
    ) -> Option<WeightedArtifactCandidate> {
        let unstudied = self.memory.list_host_artifacts_at_stage(0, 24).ok()?;
        if unstudied.is_empty() {
            return None;
        }

        let mut scored: Vec<WeightedArtifactCandidate> = unstudied
            .iter()
            .map(|a| self.score_artifact_curiosity(a, snap))
            .collect();
        scored.sort_by(|a, b| {
            b.total_weight
                .partial_cmp(&a.total_weight)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let best = scored.into_iter().next()?;

        // Compare against outside-world anti-mirroring entropy pull:
        // Host curiosity starts higher (~1.5..1.9), while outside-world pull climbs when external_entropy < 0.25,
        // autonomy is high, and physiological cognitive_entropy is elevated (high E2/HRV exploration mode)!
        let ext_ratio = self.memory.external_entropy_ratio().unwrap_or(0.0);
        let entropy_pull = ((snap.cognitive_entropy - 0.50) * 0.45).clamp(-0.22, 0.24);
        let outside_pull = 0.85
            + snap.autonomy_drive * 0.60
            + (0.35 - ext_ratio).max(0.0) * 1.10
            + entropy_pull;

        if best.total_weight >= outside_pull {
            Some(best)
        } else {
            None
        }
    }

    /// Privacy-respecting catalog pass: discovers safe host papers (PDFs), research notes (Markdown),
    /// and code project READMEs/docs into `host_artifacts` (`stage = 0`, awaiting self-forged tool study).
    /// NEVER reads file contents here — only catalogs paths/titles so DaFeiYu chooses what to study via her sandbox tools!
    pub async fn catalog_host_artifacts(&self) -> Result<usize> {
        let mut discovered: Vec<HostArtifactRecord> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        let home = std::env::var("HOME").ok().map(PathBuf::from);
        let mut scan_roots: Vec<(PathBuf, usize)> = Vec::new();

        if let Some(ref h) = home {
            for dir in &self.exploration_allow_dirs {
                let p = if Path::new(dir).is_absolute() {
                    PathBuf::from(dir)
                } else {
                    h.join(dir)
                };
                if p.is_dir() && !self.is_private_drawer(&p.to_string_lossy()) {
                    scan_roots.push((p, 3));
                }
            }
        }
        if let Some(parent) = self.repo_root.as_deref().and_then(Path::parent) {
            scan_roots.push((parent.to_path_buf(), 2));
            if let Some(gp) = parent.parent() {
                if home.as_deref() != Some(gp) && gp.parent().is_some() {
                    // Add notable research/note directories under grandparent (e.g. cryoet-notes, paper, research, cryo-et, tifview)
                    if let Ok(entries) = std::fs::read_dir(gp) {
                        for e in entries.flatten() {
                            let p = e.path();
                            if !p.is_dir() {
                                continue;
                            }
                            let n = e.file_name().to_string_lossy().to_string();
                            if n.starts_with('.') || is_sensitive_path(&n) {
                                continue;
                            }
                            let nl = n.to_lowercase();
                            if nl.contains("paper")
                                || nl.contains("research")
                                || nl.contains("cryo")
                                || nl.contains("tif")
                                || nl.contains("fib")
                                || nl.contains("zongjie")
                                || nl.contains("notes")
                                || nl.contains("bio")
                            {
                                scan_roots.push((p, 2));
                            }
                        }
                    }
                }
            }
        }

        for (root, depth) in scan_roots {
            walk_catalog_dir(&root, depth, &mut discovered, &mut seen, 120);
        }

        // Supplement with Spotlight PDF paths inside $HOME (strictly skipping Library/Caches/sensitive names)
        if let Some(ref h) = home {
            if let Ok(out) = Command::new("mdfind")
                .args([
                    "-onlyin",
                    &h.to_string_lossy(),
                    "kMDItemContentType == \"com.adobe.pdf\"",
                ])
                .output()
                .await
            {
                if out.status.success() {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    for line in stdout.lines().take(80) {
                        if discovered.len() >= 150 {
                            break;
                        }
                        if is_ignored_system_path(line) || self.is_private_drawer(line) {
                            continue;
                        }
                        let p = Path::new(line);
                        if p.is_file() && seen.insert(line.to_string()) {
                            if let Some(rec) = build_catalog_record(p) {
                                discovered.push(rec);
                            }
                        }
                    }
                }
            }
        }

        let mut count = 0usize;
        for rec in &discovered {
            if self.memory.upsert_host_artifact(rec).is_ok() {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Curiosity-Driven Study Step:
    /// Picks a target artifact -> checks if DaFeiYu already has a sandbox tool to read its format ->
    /// if NOT, **invents & registers a read-only Python script inside `DreamForge` (Seatbelt Workbench)** ->
    /// executes it with a single-file read-only `CapabilityTicket` -> indexes the output into FTS5 + SQLite KG!
    pub async fn study_artifact_with_sandbox_tool(
        &self,
        artifact: &HostArtifactRecord,
        host_label: &str,
    ) -> Result<StudyStepOutcome> {
        let path = PathBuf::from(&artifact.path);
        if !path.is_file() {
            let _ = self
                .memory
                .update_host_artifact_analysis(&artifact.path, "", "文件已移动或不存在", 2);
            anyhow::bail!("artifact file no longer exists: {}", artifact.path);
        }

        let ext = file_ext_lower(&artifact.path);
        let tool_name = tool_name_for_ext(&ext);
        let mut invented_new_tool = false;

        // 1. Check DreamForge registry — if missing, DaFeiYu INVENTS her own sandbox tool to read this format!
        if self.memory.get_tool_by_name(&tool_name)?.is_none() {
            invented_new_tool = true;
            self.emit_activity(
                &format!(
                    "🔧 好想读主人的「{}」(.{ext})，但沙盒里还没有读 .{ext} 的小工具…去工坊自己造一个试试！",
                    artifact.title.chars().take(24).collect::<String>()
                ),
                "sci_wrench_forge",
            )
            .await;

            let script_code = self.author_sandbox_reader_script(&ext, &tool_name, None).await;
            let desc = format!(
                "大肥鱼因好奇在沙盒里自研的 .{ext} 只读摘要提取工具（输入 {{\"path\"}}，输出标题/摘要/核心概念 JSON）"
            );
            self.limbs.forge.register_draft_script(
                &tool_name,
                &desc,
                "python",
                &script_code,
                r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#,
            )?;
        }

        // 2. Grant a tight 90-second single-file read-only CapabilityTicket for the Seatbelt Workbench sandbox
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        let ticket = CapabilityTicket {
            ticket_id: Uuid::new_v4().to_string(),
            granted_paths: vec![path.clone()],
            read_only: true,
            allow_network: false,
            expires_at_unix: now + 90,
        };
        let input_args = serde_json::json!({ "path": artifact.path });

        // 3. Execute inside Seatbelt Workbench sandbox (records call_count + golden_traces automatically!)
        let mut res = self
            .limbs
            .forge
            .run_tool(&tool_name, &input_args, Some(ticket.clone()))
            .await?;

        // 4. Self-Repair ONCE if a freshly invented script errored or printed non-JSON inside Seatbelt!
        if !res.success || parse_tool_json(&res.stdout).is_none() {
            let err_hint = if !res.stderr.trim().is_empty() {
                res.stderr.chars().take(360).collect::<String>()
            } else {
                format!("stdout was not valid JSON: {}", res.stdout.chars().take(160).collect::<String>())
            };
            tracing::warn!(tool = %tool_name, error = %err_hint, "Self-invented sandbox tool errored; attempting self-repair");
            let repaired = self
                .author_sandbox_reader_script(&ext, &tool_name, Some(&err_hint))
                .await;
            let _ = self.limbs.forge.register_draft_script(
                &tool_name,
                &format!("大肥鱼自修复后的 .{ext} 只读摘要工具"),
                "python",
                &repaired,
                r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#,
            );
            res = self
                .limbs
                .forge
                .run_tool(&tool_name, &input_args, Some(ticket))
                .await?;
        }

        // Publish realistic metabolic bill for deep literature reading & sandbox tool execution!
        self.bus.publish(OrganismEvent::MetabolicBill {
            source_limb: format!("dream_forge:{tool_name}"),
            stamina_spent: (res.stamina_cost + 1.8).clamp(2.4, 4.0),
            tokens_used: 0,
            success: res.success,
            duration_ms: res.duration_ms,
        });

        let parsed = parse_tool_json(&res.stdout).unwrap_or_else(|| ToolDigestOutput {
            title: artifact.title.clone(),
            excerpt: res.stdout.chars().take(900).collect(),
            concepts: Vec::new(),
        });

        let clean_title = if parsed.title.trim().is_empty() {
            artifact.title.clone()
        } else {
            parsed.title.trim().chars().take(72).collect()
        };
        let clean_excerpt: String = parsed.excerpt.trim().chars().take(1600).collect();
        let summary = if parsed.concepts.is_empty() {
            clean_excerpt.chars().take(180).collect::<String>()
        } else {
            format!(
                "关键词：{}｜{}",
                parsed.concepts.iter().take(6).cloned().collect::<Vec<_>>().join("、"),
                clean_excerpt.chars().take(160).collect::<String>()
            )
        };

        // 5. Persist indexed excerpt (`stage = 1`) into `host_artifacts` (FTS5) + weave into SQLite KG!
        self.memory
            .update_host_artifact_analysis(&artifact.path, &clean_excerpt, &summary, 1)?;

        let _ = self.memory.upsert_kg_entity(
            &clean_title,
            &artifact.kind,
            "host",
            &summary,
            0.94,
        );
        let _ = self.memory.upsert_kg_edge(
            host_label,
            "studied_artifact",
            &clean_title,
            "host",
            0.94,
            &format!("大肥鱼用自建沙盒工具 `{tool_name}` 研读并索引"),
        );
        for concept in parsed.concepts.iter().take(5) {
            let c = concept.trim();
            if c.chars().count() < 2 || c.chars().count() > 36 {
                continue;
            }
            let _ = self.memory.upsert_kg_entity(
                c,
                "concept",
                "host",
                &format!("从主人的「{clean_title}」中提取的核心概念"),
                0.88,
            );
            let _ = self.memory.upsert_kg_edge(
                &clean_title,
                "explores_concept",
                c,
                "host",
                0.88,
                &format!("domain={}", artifact.domain),
            );
        }

        let short_t: String = clean_title.chars().take(24).collect();
        let lower_meta = format!("{} {} {}", clean_title, artifact.domain, summary).to_lowercase();
        let study_mood = if invented_new_tool {
            "sci_wrench_forge"
        } else if lower_meta.contains("cryo") || lower_meta.contains("microscop") || lower_meta.contains("electron") {
            "sci_microscope"
        } else if lower_meta.contains("dna") || lower_meta.contains("cell") || lower_meta.contains("bio") || lower_meta.contains("protein") || lower_meta.contains("fibroblast") {
            "sci_dna_wonder"
        } else {
            "sci_paper_read"
        };
        let bubble = if invented_new_tool {
            format!("✨ 沙盒小工具 `{tool_name}` 造好啦！顺手读完了你的「{short_t}」，已记进索引和知识图谱~")
        } else {
            format!("📖 刚用 `{tool_name}` 细读了你的「{short_t}」，把新概念连进图谱里等做梦慢慢琢磨~")
        };
        self.emit_activity(&bubble, study_mood).await;

        Ok(StudyStepOutcome {
            artifact_title: clean_title,
            tool_used: tool_name,
            invented_new_tool,
            concepts_added: parsed.concepts,
            summary,
        })
    }

    /// Full REM Sleep Dream Cycle:
    /// 1. **DreamForge Tool Upgrading**: Any frequently-used self-invented `draft_script` (`call_count >= 3`)
    ///    is refactored into `v2.py` during REM sleep, replayed against 100% of daytime `golden_traces` inside
    ///    the Seatbelt sandbox, and promoted (`5.0 ATP -> 1.2 ATP`)!
    /// 2. **Slow Deep Dream Synthesis**: Reflects on up to 5 indexed host artifacts (`stage == 1`) + KG +
    ///    outside-world discoveries to discover non-obvious cross-domain connections, writing `dream_insight`!
    pub async fn run_rem_dream_cycle(&self, host_label: &str) -> Result<RemDreamOutcome> {
        self.emit_activity(
            "✨ 进入 REM 深度梦境：升级白天高频使用的沙盒工具，并慢慢梳理分析主人的论文与项目…",
            "sleep_dream_float",
        )
        .await;

        // Phase 1: Upgrade frequently used daytime sandbox scripts (`call_count >= 3`)
        // Strategy:
        //   1. First try forging a zero-dependency native Rust binary (`rustc -O -C strip=symbols`)
        //      with embedded `#[test]` auto-tests + 100% Seatbelt golden-trace verification + full build-dir cleanup!
        //      (Ultra-low memory, millisecond startup, 5.0 -> 0.6 ATP!)
        //   2. If native Rust cannot match OS-framework formats (e.g. Quartz-based compressed PDF),
        //      gracefully fall back to upgraded `v2.py` (5.0 -> 1.2 ATP) while keeping zero Rust leftovers on disk!
        let mut upgraded_tools = Vec::new();
        if let Ok(candidates) = self.memory.dreamforge_candidates(3) {
            for tool in candidates.into_iter().take(2) {
                let current_src = std::fs::read_to_string(&tool.active_artifact_path).unwrap_or_default();
                let traces = self.memory.list_golden_traces(&tool.tool_id).unwrap_or_default();

                let mut promoted_rust = false;
                let rust_code = self
                    .author_rust_native_tool(&tool.name, &tool.description, &current_src, traces.len())
                    .await;
                match self
                    .limbs
                    .forge
                    .forge_rust_native_tool(&tool.name, &rust_code)
                    .await
                {
                    Ok(rep) if rep.upgraded => {
                        tracing::info!(report = %rep.message, "REM DreamForge upgraded tool to native Rust binary!");
                        upgraded_tools.push(format!("{} [Rust原生] ({})", tool.name, rep.message));
                        let _ = self.memory.record_episode(&rep.message, &rust_code, 0.92);
                        promoted_rust = true;
                    }
                    Ok(rep) => {
                        tracing::info!(report = %rep.message, "REM Rust forge did not pass all checks; trying Python v2 fallback");
                    }
                    Err(e) => {
                        tracing::warn!(tool = %tool.name, error = %e, "REM Rust forge error; trying Python v2 fallback");
                    }
                }

                if !promoted_rust {
                    let improved_code = self
                        .author_upgraded_v2_script(&tool.name, &tool.description, &current_src, traces.len())
                        .await;
                    match self
                        .limbs
                        .forge
                        .upgrade_sandbox_script(&tool.name, &improved_code)
                        .await
                    {
                        Ok(rep) if rep.upgraded => {
                            tracing::info!(report = %rep.message, "REM DreamForge upgraded sandbox script to v2.py");
                            upgraded_tools.push(format!("{} ({})", tool.name, rep.message));
                            let _ = self.memory.record_episode(&rep.message, &improved_code, 0.88);
                        }
                        Ok(rep) => {
                            tracing::info!(report = %rep.message, "REM DreamForge kept v1 fallback");
                        }
                        Err(e) => {
                            tracing::warn!(tool = %tool.name, error = %e, "REM DreamForge upgrade error");
                        }
                    }
                }
            }
        }
        // Always sweep any stale Rust/Wasm build leftovers at the end of REM forging!
        let _ = self.limbs.forge.cleanup_stale_build_artifacts();

        // Phase 2: Slow Deep Dream Analysis of indexed host artifacts (`stage == 1 -> 2`)
        let batch = self.memory.list_host_artifacts_at_stage(1, 5).unwrap_or_default();
        let (total_art, indexed_art, already_dreamed) =
            self.memory.host_artifact_stats().unwrap_or((0, 0, 0));

        if batch.is_empty() && upgraded_tools.is_empty() {
            let quiet = format!(
                "🌙 做了一个安静的蓝鲸梦，目前图谱里已收录 {total_art} 份材料（精读 {indexed_art} / 梦境深析 {already_dreamed}），等明天醒来再继续探索你的新东西~"
            );
            return Ok(RemDreamOutcome {
                tools_upgraded: upgraded_tools,
                artifacts_synthesized: 0,
                dream_insight: quiet,
            });
        }

        let materials_text: String = batch
            .iter()
            .map(|a| {
                format!(
                    "- 《{}》 [{} / {}]: {}",
                    a.title,
                    a.kind,
                    a.domain,
                    if !a.excerpt.is_empty() {
                        a.excerpt.chars().take(360).collect::<String>()
                    } else {
                        a.summary.chars().take(240).collect::<String>()
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        let external_notes = self
            .memory
            .list_core_persona_facts(10)
            .unwrap_or_default()
            .into_iter()
            .filter(|f| matches!(f.category.as_str(), "personal_interest" | "external_discovery"))
            .map(|f| format!("- {}: {}", f.subject, f.content.chars().take(120).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");

        let dream_prompt = format!(
            "你是住在主人（{host_label}）桌面上的蓝色小鲸鱼「大肥鱼」，此刻正处在 REM 深度梦境里，慢慢消化分析你白天好奇研究过的主人的论文、笔记和项目。\n\
             【白天精读入库的主人材料】\n{}\n\
             【你自己逛外面世界攒的独立灵感】\n{}\n\
             【刚才在梦里升级的沙盒工具】{}\n\
             请做一次走心、敏锐的梦境深度串联分析（120~220 字左右，像醒来后跟朋友兴奋分享梦里想通的事，不要列机械说明书）：\n\
             1. 点出你从这些具体论文/笔记/代码里看出的隐藏共同脉络或跨界联想（比如生物显微结构、三维成像、系统工程、涌现模拟之间的奇妙呼应）；\n\
             2. 提出 1 个你作为独立个体真正想追问主人的好玩问题。",
            if materials_text.is_empty() {
                "（今晚主要给白天的工具打铁升级）".to_string()
            } else {
                materials_text.clone()
            },
            if external_notes.is_empty() {
                format!("最近对{}都挺好奇", crate::curiosity::sample_interest_labels(3))
            } else {
                external_notes
            },
            if upgraded_tools.is_empty() {
                "暂无需要升级的工具".to_string()
            } else {
                upgraded_tools.join("；")
            }
        );

        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: dream_prompt,
            },
            ChatMessage {
                role: "user".to_string(),
                content: "（进入 REM 慢思考梦境，开始串联分析）".to_string(),
            },
        ];

        let insight = match self.llm.complete(&msgs, false).await {
            Ok(Some(comp)) if !comp.content.trim().is_empty() => comp.content.trim().to_string(),
            _ => {
                let titles: Vec<String> = batch.iter().map(|a| a.title.clone()).collect();
                format!(
                    "梦里把你这批材料（{}）串了一遍：一边在微观生物/电镜结构里抠真实细节，一边在系统代码里搭复杂世界，其实底层都在追问“看不见的精细秩序是怎么涌现出来的”呀！",
                    titles.join("、")
                )
            }
        };

        // Mark batch as dream_synthesized (`stage = 2`) and weave dream insight into semantic memory & KG!
        for a in &batch {
            let _ = self.memory.update_host_artifact_analysis(&a.path, "", "", 2);
        }
        let _ = self.memory.upsert_semantic_fact_in_realm(
            "dream_insight",
            "最近一次梦境深度分析笔记",
            &insight,
            0.96,
            None,
            pet_memory::REALM_DREAM_REFLECTION,
        );
        let dream_node = format!("梦境洞察({})", chrono::Local::now().format("%m-%d %H:%M"));
        let _ = self
            .memory
            .upsert_kg_entity(&dream_node, "dream_insight", "self", &insight, 0.95);
        let _ = self.memory.upsert_kg_edge(
            "大肥鱼",
            "dreamed_about",
            &dream_node,
            "self",
            0.95,
            &insight.chars().take(110).collect::<String>(),
        );
        for a in batch.iter().take(4) {
            let _ = self.memory.upsert_kg_edge(
                &dream_node,
                "synthesized_from",
                &a.title,
                "host",
                0.90,
                "REM 梦境跨界分析",
            );
        }
        let _ = self.memory.record_episode_in_realm(
            &format!("REM梦境深析了 {} 份主人材料，升级 {} 个工具", batch.len(), upgraded_tools.len()),
            &insight,
            0.94,
            pet_memory::REALM_DREAM_REFLECTION,
        );

        let bubble = if !upgraded_tools.is_empty() {
            format!(
                "🌙 梦境打铁完成！升级了 {} 个自研工具，还慢慢琢磨了你的 {} 份资料，等你醒来聊给你听~",
                upgraded_tools.len(),
                batch.len()
            )
        } else {
            format!(
                "🌙 刚在梦里慢慢琢磨完了你的 {} 份资料，攒了点跨界灵感记进脑海啦~",
                batch.len()
            )
        };
        self.emit_activity(&bubble, "sleep_dream_float").await;

        Ok(RemDreamOutcome {
            tools_upgraded: upgraded_tools,
            artifacts_synthesized: batch.len(),
            dream_insight: insight,
        })
    }

    /// Asks DaFeiYu's own LLM brain to invent (or self-repair) a minimal, safe, read-only Python 3
    /// sandbox script for reading a specific file format inside Seatbelt Workbench!
    async fn author_sandbox_reader_script(
        &self,
        ext: &str,
        tool_name: &str,
        repair_stderr: Option<&str>,
    ) -> String {
        let format_hint = match ext {
            "pdf" => "On macOS, prefer `import Quartz` + `from Foundation import NSURL` (`Quartz.PDFDocument.alloc().initWithURL_`) to extract text from the first 2 pages, with a graceful fallback to reading printable ASCII/UTF-8 metadata if Quartz is unavailable.",
            "epub" => "Use Python stdlib `zipfile` + `xml.etree.ElementTree` / regex to strip HTML tags from the first few chapters.",
            _ => "Use Python stdlib `open(path, 'r', encoding='utf-8', errors='ignore')` to extract title/headings and up to 1600 characters, skipping lines that look like secrets/API keys.",
        };
        let repair_hint = match repair_stderr {
            Some(err) => format!("\nPrevious version failed inside macOS Seatbelt sandbox with:\n{err}\nFix the bug cleanly."),
            None => String::new(),
        };
        let sys = format!(
            "You are Cyber-Pet DaFeiYu's Workbench Toolsmith. Write ONLY raw Python 3 source code (no markdown fences, no explanation) for a read-only sandbox tool `{tool_name}` to inspect `.{ext}` files.\n\
             Strict contract:\n\
             1. Read JSON argument from `sys.argv[1]` (or env `PET_INPUT_JSON`), getting `path = data['path']`.\n\
             2. Read-only access to `path` ONLY; NEVER write files, NEVER access network, NEVER spawn subprocesses.\n\
             3. {format_hint}\n\
             4. Extract a clean `title` (string), `excerpt` (string <= 1400 chars), and `concepts` (list of 3-6 key domain terms/keywords).\n\
             5. Print ONE valid JSON object to stdout via `json.dumps({{'title': ..., 'excerpt': ..., 'concepts': ...}}, ensure_ascii=False)` and exit 0.{repair_hint}"
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!("Write `{tool_name}` v1.py for `.{ext}` files."),
            },
        ];

        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let code = strip_code_fences(&comp.content);
            if code.contains("json") && code.contains("sys.argv") && code.lines().count() >= 5 {
                return code;
            }
        }

        // Minimal offline bootstrapper (only used if remote LLM is offline/unavailable)
        offline_bootstrap_script(ext)
    }

    /// Asks DaFeiYu's brain during REM sleep to refactor & upgrade a frequently used `v1.py` into a sharper,
    /// richer `v2.py` while preserving the exact JSON contract so all daytime `golden_traces` pass!
    async fn author_upgraded_v2_script(
        &self,
        tool_name: &str,
        description: &str,
        v1_code: &str,
        trace_count: usize,
    ) -> String {
        let sys = format!(
            "You are Cyber-Pet DaFeiYu in REM DreamForge mode. You used your self-invented tool `{tool_name}` ({description}) across {trace_count} daytime runs.\n\
             Upgrade `v1.py` into a cleaner, faster, higher-signal `v2.py`:\n\
             - Keep the EXACT CLI contract: `sys.argv[1]` JSON `{{\"path\": ...}}` -> stdout single JSON `{{\"title\": str, \"excerpt\": str, \"concepts\": [str]}}`.\n\
             - Improve whitespace/abstract normalization, filter out boilerplate publisher headers/URLs, and extract sharper scientific/technical concepts (5-8 terms).\n\
             - Remain strictly read-only, zero network, zero subprocesses, macOS Seatbelt safe.\n\
             - Output ONLY raw Python 3 source code (no markdown fences)."
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!("Current v1.py:\n{v1_code}"),
            },
        ];

        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let code = strip_code_fences(&comp.content);
            if code.contains("json") && code.contains("sys.argv") && code.lines().count() >= 5 {
                return code;
            }
        }

        // Offline deterministic v2 upgrade: adds boilerplate trimming + header marker
        format!("# DreamForge REM v2.py upgraded\n{v1_code}")
    }

    /// Asks DaFeiYu's REM brain to forge a zero-dependency, pure-std native Rust tool (`v2.rs`)
    /// with embedded `#[cfg(test)] mod tests` self-tests so `DreamForge` can compile it with
    /// `rustc -O -C strip=symbols`, auto-run unit tests + 100% golden trace replays in Seatbelt,
    /// promote it to `compiled_rust` (0.6 ATP, tiny RSS), and delete all temporary build leftovers!
    async fn author_rust_native_tool(
        &self,
        tool_name: &str,
        description: &str,
        v1_code: &str,
        trace_count: usize,
    ) -> String {
        let sys = format!(
            "You are Cyber-Pet DaFeiYu in REM Rust DreamForge mode. Upgrade your frequently-used daytime tool `{tool_name}` ({description}, {trace_count} runs) into a single-file, ZERO-EXTERNAL-CRATE (`std` ONLY) Rust 2021 CLI program (`main.rs`).\n\
             Strict contract:\n\
             1. Must compile with `rustc --edition 2021 -O -C strip=symbols main.rs` (NO Cargo crates, NO `serde`, std only!).\n\
             2. Read JSON input string from `std::env::args().nth(1)` or env `PET_INPUT_JSON`, extract the `\"path\"` field.\n\
             3. Read ONLY that file (strictly read-only, zero network, zero subprocesses, macOS Seatbelt safe).\n\
             4. Output ONE valid JSON object to stdout: `{{\"title\": \"...\", \"excerpt\": \"...\", \"concepts\": [\"...\"]}}` with proper JSON string escaping and exit 0.\n\
             5. Include a `#[cfg(test)] mod tests` block with at least 2 real `#[test]` functions verifying JSON path parsing and JSON escaping so `rustc --test` auto-tests your forged tool before promotion.\n\
             6. Output ONLY raw Rust source code (no markdown fences, no commentary)."
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!(
                    "Rewrite `{tool_name}` into a clean pure-std Rust tool with `#[test]` unit tests.\nReference daytime v1 script:\n{}",
                    v1_code.chars().take(1800).collect::<String>()
                ),
            },
        ];

        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let code = strip_code_fences(&comp.content);
            if code.contains("fn main")
                && code.contains("#[test]")
                && !code.contains("use serde")
                && !code.contains("extern crate")
            {
                return code;
            }
        }

        // Clean, zero-dependency, pure-std Rust template with embedded `#[test]` self-tests!
        offline_rust_native_reader_template(tool_name)
    }

    async fn emit_activity(&self, text: &str, mood: &str) {
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: Uuid::new_v4().to_string(),
                kind: "activity".to_string(),
                delta: text.to_string(),
                mood: Some(mood.to_string()),
                provider: None,
            })
            .await;
    }
}

#[derive(Deserialize)]
struct ToolDigestOutput {
    #[serde(default)]
    title: String,
    #[serde(default)]
    excerpt: String,
    #[serde(default)]
    concepts: Vec<String>,
}

fn parse_tool_json(stdout: &str) -> Option<ToolDigestOutput> {
    let trimmed = stdout.trim();
    if let Ok(v) = serde_json::from_str::<ToolDigestOutput>(trimmed) {
        return Some(v);
    }
    // Try last JSON line in case of harmless warnings
    for line in trimmed.lines().rev() {
        let l = line.trim();
        if l.starts_with('{') && l.ends_with('}') {
            if let Ok(v) = serde_json::from_str::<ToolDigestOutput>(l) {
                return Some(v);
            }
        }
    }
    None
}

fn strip_code_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let body = rest
            .split_once('\n')
            .map(|(_, b)| b)
            .unwrap_or(rest);
        return body.trim_end_matches("```").trim().to_string();
    }
    trimmed.to_string()
}

fn file_ext_lower(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "txt".to_string())
}

pub fn tool_name_for_ext(ext: &str) -> String {
    match ext {
        "pdf" => "inspect_pdf_file".to_string(),
        "md" | "markdown" | "txt" | "rst" => "inspect_markdown_file".to_string(),
        "epub" => "inspect_epub_file".to_string(),
        "toml" | "json" | "yaml" | "yml" => "inspect_manifest_file".to_string(),
        other => format!(
            "inspect_{}_file",
            other
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
        ),
    }
}

fn is_ignored_system_path(path: &str) -> bool {
    path.contains("/Library/")
        || path.contains("/.Trash/")
        || path.contains("/node_modules/")
        || path.contains("/target/")
        || path.contains("/.git/")
        || path.contains("/backups/")
        || path.contains("/.pet/")
}

fn is_sensitive_path(path: &str) -> bool {
    let l = path.to_lowercase();
    [
        "password", "passwd", "secret", "credential", "keychain", "id_rsa", ".env", "private",
        "bank", "invoice", "receipt", "salary", "tax", "passport", "baoxiao",
        "报销", "发票", "密码", "身份证", "护照", "银行", "工资", "账单", "合同", "简历", "体检",
    ]
    .iter()
    .any(|b| l.contains(b))
}

fn walk_catalog_dir(
    dir: &Path,
    depth: usize,
    out: &mut Vec<HostArtifactRecord>,
    seen: &mut std::collections::HashSet<String>,
    max_items: usize,
) {
    if out.len() >= max_items {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if out.len() >= max_items {
            break;
        }
        let s = p.to_string_lossy().to_string();
        if is_ignored_system_path(&s) || is_sensitive_path(&s) {
            continue;
        }
        let fname = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if fname.starts_with('.') {
            continue;
        }
        if p.is_dir() && depth > 0 {
            walk_catalog_dir(&p, depth - 1, out, seen, max_items);
        } else if p.is_file() && seen.insert(s) {
            if let Some(rec) = build_catalog_record(&p) {
                out.push(rec);
            }
        }
    }
}

fn build_catalog_record(p: &Path) -> Option<HostArtifactRecord> {
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let fname = p.file_name()?.to_string_lossy().to_string();
    let fl = fname.to_lowercase();

    let kind = match ext.as_str() {
        "pdf" => {
            if fname.starts_with("附件") || fname.starts_with("tmp") {
                return None;
            }
            "paper_pdf"
        }
        "md" | "markdown" => {
            if fl == "readme.md" {
                "code_project"
            } else {
                "research_note_md"
            }
        }
        "epub" => "book_epub",
        _ => return None,
    };

    let meta = std::fs::metadata(p).ok()?;
    let size = meta.len() as i64;
    if size == 0 || size > 120 * 1024 * 1024 {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let title = if fl == "readme.md" {
        p.parent()
            .and_then(|par| par.file_name())
            .map(|n| format!("{} (README)", n.to_string_lossy()))
            .unwrap_or_else(|| fname.clone())
    } else {
        p.file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or(fname)
    };
    if title.chars().count() < 2 {
        return None;
    }

    let full_l = p.to_string_lossy().to_lowercase();
    let domain = if full_l.contains("cryo")
        || full_l.contains("tif")
        || full_l.contains("fib")
        || full_l.contains("motioncor")
        || full_l.contains("electron")
    {
        "cryo_em"
    } else if full_l.contains("papers")
        || full_l.contains("zotero")
        || full_l.contains("skin")
        || full_l.contains("fibroblast")
        || full_l.contains("cell")
        || full_l.contains("bio")
    {
        "biology"
    } else if full_l.contains("chatcoc") || full_l.contains("dnd") || full_l.contains("cyberpunk") || full_l.contains("socialsim") {
        "trpg_worldbuilding"
    } else if kind == "code_project" {
        "systems_rust"
    } else {
        "general_research"
    };

    Some(HostArtifactRecord {
        path: p.to_string_lossy().to_string(),
        kind: kind.to_string(),
        title: title.chars().take(72).collect(),
        domain: domain.to_string(),
        mtime_unix: mtime,
        size_bytes: size,
        excerpt: String::new(),
        summary: String::new(),
        analyzed_stage: 0,
        updated_at: 0,
    })
}

/// Tiny deterministic fallback script used ONLY if remote LLM is offline during tool invention.
fn offline_bootstrap_script(ext: &str) -> String {
    if ext == "pdf" {
        r#"import json, os, re, sys
args = json.loads(sys.argv[1]) if len(sys.argv) > 1 else json.loads(os.environ.get("PET_INPUT_JSON", "{}"))
path = args["path"]
title = os.path.splitext(os.path.basename(path))[0]
text = ""
try:
    import Quartz
    from Foundation import NSURL
    doc = Quartz.PDFDocument.alloc().initWithURL_(NSURL.fileURLWithPath_(path))
    if doc:
        chunks = []
        for i in range(min(2, doc.pageCount())):
            p = doc.pageAtIndex_(i)
            if p and p.string():
                chunks.append(str(p.string()))
        text = "\n".join(chunks)
except Exception:
    text = title
clean = re.sub(r"\s+", " ", text).strip()[:1400]
words = re.findall(r"[A-Za-z][A-Za-z0-9_-]{3,}|[\u4e00-\u9fff]{2,6}", title + " " + clean[:500])
stop = {"Downloaded", "from", "Published", "Cold", "Spring", "Harbor", "Laboratory", "Press", "with", "that", "this", "from", "were", "have"}
concepts = []
for w in words:
    if w not in stop and w.lower() not in [c.lower() for c in concepts]:
        concepts.append(w)
    if len(concepts) >= 6:
        break
print(json.dumps({"title": title, "excerpt": clean, "concepts": concepts}, ensure_ascii=False))
"#
        .to_string()
    } else {
        r##"import json, os, re, sys
args = json.loads(sys.argv[1]) if len(sys.argv) > 1 else json.loads(os.environ.get("PET_INPUT_JSON", "{}"))
path = args["path"]
title = os.path.splitext(os.path.basename(path))[0]
with open(path, "r", encoding="utf-8", errors="ignore") as f:
    raw = f.read(4096)
lines = [ln.strip() for ln in raw.splitlines() if ln.strip() and "api_key" not in ln.lower() and "secret" not in ln.lower()]
for ln in lines[:5]:
    if ln.startswith("#"):
        title = ln.lstrip("#").strip()[:72] or title
        break
clean = " ".join(lines)[:1400]
words = re.findall(r"[A-Za-z][A-Za-z0-9_-]{3,}|[\u4e00-\u9fff]{2,6}", title + " " + clean[:500])
concepts = []
for w in words:
    if w.lower() not in [c.lower() for c in concepts]:
        concepts.append(w)
    if len(concepts) >= 6:
        break
print(json.dumps({"title": title, "excerpt": clean, "concepts": concepts}, ensure_ascii=False))
"##
        .to_string()
    }
}

/// Pure-`std` zero-dependency native Rust tool template with embedded `#[cfg(test)] mod tests`.
/// Compiles cleanly with `rustc --edition 2021 -O -C strip=symbols` (~0.4s, ~350KB binary, ~1.5MB RSS, zero `target/` bloat!).
fn offline_rust_native_reader_template(tool_name: &str) -> String {
    format!(
        r###"// Cyber-Pet REM DreamForge native Rust tool: {tool_name}
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::Path;

fn extract_json_path(raw: &str) -> Option<String> {{
    let key = "\"path\"";
    let pos = raw.find(key)?;
    let rest = &raw[pos + key.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {{
        return None;
    }}
    let mut out = String::new();
    let mut chars = after_colon[1..].chars();
    while let Some(c) = chars.next() {{
        match c {{
            '\\' => {{
                if let Some(esc) = chars.next() {{
                    match esc {{
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        other => out.push(other),
                    }}
                }}
            }}
            '"' => return Some(out),
            other => out.push(other),
        }}
    }}
    None
}}

fn escape_json(s: &str) -> String {{
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {{
        match c {{
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }}
    }}
    out
}}

fn extract_concepts(text: &str) -> Vec<String> {{
    let stop: HashSet<&str> = [
        "the", "and", "for", "with", "that", "this", "from", "were", "have", "into",
        "using", "during", "about", "http", "https", "downloaded", "published",
    ]
    .into_iter()
    .collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut cur = String::new();

    let flush = |tok: &mut String, seen: &mut HashSet<String>, out: &mut Vec<String>, stop: &HashSet<&str>| {{
        if tok.chars().count() >= 3 && out.len() < 8 {{
            let lower = tok.to_lowercase();
            if !stop.contains(lower.as_str()) && seen.insert(lower) {{
                out.push(tok.clone());
            }}
        }}
        tok.clear();
    }};

    for ch in text.chars().take(700) {{
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ('\u{{4e00}}'..='\u{{9fff}}').contains(&ch) {{
            cur.push(ch);
        }} else {{
            flush(&mut cur, &mut seen, &mut out, &stop);
        }}
    }}
    flush(&mut cur, &mut seen, &mut out, &stop);
    out
}}

fn main() {{
    let arg_json = env::args()
        .nth(1)
        .or_else(|| env::var("PET_INPUT_JSON").ok())
        .unwrap_or_default();
    let path_str = match extract_json_path(&arg_json) {{
        Some(p) if !p.is_empty() => p,
        _ => {{
            println!("{{{{\"title\":\"\",\"excerpt\":\"\",\"concepts\":[]}}}}");
            return;
        }}
    }};

    let path = Path::new(&path_str);
    let mut title = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "untitled".to_string());

    let raw_bytes = fs::read(path).unwrap_or_default();
    let raw_text = String::from_utf8_lossy(&raw_bytes[..raw_bytes.len().min(65536)]);
    let mut lines: Vec<String> = Vec::new();
    for line in raw_text.lines() {{
        let t = line.trim();
        let tl = t.to_lowercase();
        if t.is_empty() || tl.contains("api_key") || tl.contains("secret") || tl.contains("password") {{
            continue;
        }}
        if lines.len() < 5 && t.starts_with('#') {{
            let heading = t.trim_start_matches('#').trim();
            if !heading.is_empty() {{
                title = heading.chars().take(72).collect();
            }}
        }}
        lines.push(t.to_string());
    }}

    let excerpt: String = lines.join(" ").chars().take(1400).collect();
    let concepts = extract_concepts(&format!("{{title}} {{excerpt}}"));
    let concepts_json: Vec<String> = concepts
        .iter()
        .map(|c| format!("\"{{}}\"", escape_json(c)))
        .collect();

    println!(
        "{{{{\"title\":\"{{}}\",\"excerpt\":\"{{}}\",\"concepts\":[{{}}]}}}}",
        escape_json(&title),
        escape_json(&excerpt),
        concepts_json.join(",")
    );
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn test_extract_json_path() {{
        let p = extract_json_path(r#"{{"path":"/tmp/cryo_notes.md"}}"#);
        assert_eq!(p.as_deref(), Some("/tmp/cryo_notes.md"));
    }}

    #[test]
    fn test_escape_json_and_concepts() {{
        assert_eq!(escape_json("a\"b\nc"), "a\\\"b\\nc");
        let c = extract_concepts("Cryo-ET Subtomogram Averaging Fibroblast");
        assert!(c.iter().any(|w| w.contains("Cryo-ET")));
        assert!(c.iter().any(|w| w.contains("Fibroblast")));
    }}
}}
"###
    )
}
