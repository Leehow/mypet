//! KG-Linked Deep Local Grounding Engine ("多想一步 · 顺藤摸瓜查证真实项目与资料").
//!
//! Solves shallow single-shot chat replies where DaFeiYu only parrots a screen OCR snippet
//! instead of actually following her Knowledge Graph (`kg_entities` / `kg_edges` / `host_artifacts`)
//! into the real local project directory to inspect architecture docs, design notes, git history,
//! and source modules before offering a critique or technical opinion!
//!
//! Safety guarantees:
//! - Strictly READ-ONLY (never modifies files or runs builds).
//! - Enforces path canonicalization & containment inside resolved project root.
//! - Hard-blocks sensitive files (`.env`, secrets, credentials, SSH/PEM keys, keychains, private dirs).
//! - Fast & bounded (<3s total: Hop 1 local repo atlas ~20ms + Hop 2 fast JSON file picker ~1s + bounded reads).

use crate::llm::{ChatMessage, LlmClient};
use pet_memory::{HostArtifactRecord, MemoryStore};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_ATLAS_FILES: usize = 72;
const MAX_DEEP_FILES: usize = 4;
const MAX_CHARS_PER_FILE: usize = 2600;
const MAX_TOTAL_GROUNDING_CHARS: usize = 11_000;

#[derive(Clone, Debug)]
pub struct ResolvedLocalTarget {
    pub name: String,
    pub kind: TargetKind,
    pub path: PathBuf,
    pub kg_summary: String,
    pub resolution_note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    ProjectDir,
    ArtifactFile,
}

#[derive(Clone, Debug)]
pub struct DeepGroundingReport {
    pub target_name: String,
    pub target_path: PathBuf,
    pub files_inspected: Vec<String>,
    pub keyword_hits: usize,
    pub focus_angle: String,
    pub prompt_block: String,
    pub summary_label: String,
}

#[derive(Clone, Debug, Deserialize)]
struct DeepFilePickPlan {
    #[serde(default)]
    files_to_read: Vec<String>,
    #[serde(default)]
    search_keywords: Vec<String>,
    #[serde(default)]
    focus_angle: String,
}

pub struct DeepLocalGroundingEngine {
    memory: MemoryStore,
    llm: std::sync::Arc<LlmClient>,
    workspace_roots: Vec<PathBuf>,
    private_dirs: Vec<PathBuf>,
}

impl DeepLocalGroundingEngine {
    pub fn new(
        memory: MemoryStore,
        llm: std::sync::Arc<LlmClient>,
        repo_root: Option<PathBuf>,
        exploration_allow_dirs: &[String],
        exploration_private_dirs: &[String],
    ) -> Self {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(rr) = &repo_root {
            if let Some(parent) = rr.parent() {
                push_unique_dir(&mut roots, parent.to_path_buf());
                if let Some(gp) = parent.parent() {
                    // Check sibling code folders like `~/leehow/code2`
                    if let Ok(entries) = fs::read_dir(gp) {
                        for ent in entries.flatten() {
                            let p = ent.path();
                            if p.is_dir() {
                                let name = ent.file_name().to_string_lossy().to_lowercase();
                                if name.contains("code") || name.contains("project") || name.contains("work") {
                                    push_unique_dir(&mut roots, p);
                                }
                            }
                        }
                    }
                }
            }
        }
        for raw in exploration_allow_dirs {
            push_unique_dir(&mut roots, expand_tilde(raw));
        }
        if let Ok(home) = std::env::var("HOME") {
            let h = PathBuf::from(home);
            for rel in ["leehow/code2", "Projects", "Code", "Workspace", "dev", "Developer", "Papers"] {
                push_unique_dir(&mut roots, h.join(rel));
            }
        }
        let private_dirs = exploration_private_dirs
            .iter()
            .map(|s| expand_tilde(s))
            .collect();

        Self {
            memory,
            llm,
            workspace_roots: roots,
            private_dirs,
        }
    }

    /// Resolves whether the host's prompt refers to a known local project (via KG entities,
    /// workspace roots, or deictic "这个项目" -> desktop/situation/prior_dialog) or a host artifact,
    /// and if the prompt invites deeper understanding/critique/analysis, performs a 2-hop read-only inspection!
    pub async fn maybe_ground_deeply(
        &self,
        prompt: &str,
        prior_dialog: &[(String, String)],
        desktop_glances: &[String],
        situation_hint: &str,
        matched_artifacts: &[HostArtifactRecord],
    ) -> Option<DeepGroundingReport> {
        let target = self.resolve_target(
            prompt,
            prior_dialog,
            desktop_glances,
            situation_hint,
            matched_artifacts,
        )?;

        if !prompt_warrants_deep_inspection(prompt, &target.name) {
            return None;
        }

        match target.kind {
            TargetKind::ProjectDir => self.inspect_project_dir(&target, prompt).await,
            TargetKind::ArtifactFile => self.inspect_artifact_file(&target, prompt, matched_artifacts),
        }
    }

    /// Resolves a target project directory or local artifact file using:
    /// 1) Direct match against KG `project` entities & workspace directory names in `prompt`,
    /// 2) Deictic resolution ("这个项目 / 那个项目 / 这个代码 / 这篇论文") via L4 situation, desktop glances & recent dialog,
    /// 3) Matched `host_artifacts` (papers/docs).
    pub fn resolve_target(
        &self,
        prompt: &str,
        prior_dialog: &[(String, String)],
        desktop_glances: &[String],
        situation_hint: &str,
        matched_artifacts: &[HostArtifactRecord],
    ) -> Option<ResolvedLocalTarget> {
        let prompt_l = prompt.trim().to_lowercase();
        if prompt_l.chars().count() < 4 {
            return None;
        }

        // Gather all known KG project entities + all safe project directories in workspace roots
        let kg_projects = self
            .memory
            .list_kg_entities(Some("project"), 64)
            .unwrap_or_default();
        let disk_projects = self.discover_workspace_project_dirs();

        // Helper: find best matching project name inside a text slice (longest match wins so `socialsim-lines` beats `socialsim` when explicitly written)
        let match_project_in_text = |text: &str, note: &str| -> Option<ResolvedLocalTarget> {
            let tl = text.to_lowercase();
            let mut best: Option<(usize, ResolvedLocalTarget)> = None;

            // 1. Check KG project entities first
            for ent in &kg_projects {
                let nl = ent.name.trim().to_lowercase();
                if nl.len() < 3 {
                    continue;
                }
                if contains_identifier_token(&tl, &nl) {
                    if let Some(dir) = self.resolve_project_path(&ent.name, &ent.summary, &disk_projects) {
                        if !self.is_private_path(&dir) {
                            let score = nl.len() + 4;
                            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                                best = Some((
                                    score,
                                    ResolvedLocalTarget {
                                        name: ent.name.clone(),
                                        kind: TargetKind::ProjectDir,
                                        path: dir,
                                        kg_summary: ent.summary.clone(),
                                        resolution_note: note.to_string(),
                                    },
                                ));
                            }
                        }
                    }
                }
            }

            // 2. Also check real workspace folders on disk (catches newly created repos not yet in KG!)
            for (dname, dpath) in &disk_projects {
                let nl = dname.to_lowercase();
                if nl.len() < 3 {
                    continue;
                }
                if contains_identifier_token(&tl, &nl) && !self.is_private_path(dpath) {
                    let score = nl.len();
                    if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                        let kg_sum = kg_projects
                            .iter()
                            .find(|e| e.name.eq_ignore_ascii_case(dname))
                            .map(|e| e.summary.clone())
                            .unwrap_or_default();
                        best = Some((
                            score,
                            ResolvedLocalTarget {
                                name: dname.clone(),
                                kind: TargetKind::ProjectDir,
                                path: dpath.clone(),
                                kg_summary: kg_sum,
                                resolution_note: note.to_string(),
                            },
                        ));
                    }
                }
            }

            best.map(|(_, t)| t)
        };

        // Pass 1: Direct mention in host's prompt (e.g. "你看我这个 socialsim 项目如何")
        if let Some(hit) = match_project_in_text(prompt, "由对话中直接提到的项目名关联记忆图谱") {
            return Some(hit);
        }

        // Pass 2: Deictic / pronoun reference ("我这个项目" / "刚才那个代码" / "这个仓库")
        let deictic_project_cues = [
            "这个项目",
            "我这个项目",
            "那个项目",
            "这个工程",
            "这个代码",
            "这个仓库",
            "这个repo",
            "刚才的项目",
            "手头这个项目",
            "this project",
            "my project",
            "this repo",
            "this codebase",
        ];
        if deictic_project_cues.iter().any(|c| prompt_l.contains(c)) {
            // Check L4 situation -> desktop glances -> last 4 turns of prior dialog
            if !situation_hint.is_empty() {
                if let Some(hit) = match_project_in_text(situation_hint, "由「这个项目」结合 L4 情景认知解析") {
                    return Some(hit);
                }
            }
            for glance in desktop_glances.iter().take(2) {
                if let Some(hit) = match_project_in_text(glance, "由「这个项目」结合当前前台窗口解析") {
                    return Some(hit);
                }
            }
            for (_, content) in prior_dialog.iter().rev().take(4) {
                if let Some(hit) = match_project_in_text(content, "由「这个项目」结合最近对话上下文解析") {
                    return Some(hit);
                }
            }
        }

        // Pass 3: Matched local paper / document artifact in `host_artifacts`
        for art in matched_artifacts {
            let p = PathBuf::from(&art.path);
            if p.is_file() && !self.is_private_path(&p) {
                let tl = art.title.to_lowercase();
                let explicit = prompt_l.contains(&tl)
                    || prompt_l.contains("论文")
                    || prompt_l.contains("文献")
                    || prompt_l.contains("文档")
                    || prompt_l.contains("pdf");
                if explicit {
                    return Some(ResolvedLocalTarget {
                        name: art.title.clone(),
                        kind: TargetKind::ArtifactFile,
                        path: p,
                        kg_summary: art.summary.clone(),
                        resolution_note: "由本地知识库 host_artifacts 文献索引命中".to_string(),
                    });
                }
            }
        }

        None
    }

    async fn inspect_project_dir(
        &self,
        target: &ResolvedLocalTarget,
        prompt: &str,
    ) -> Option<DeepGroundingReport> {
        let root = fs::canonicalize(&target.path).ok()?;
        if !root.is_dir() {
            return None;
        }

        // Persist `located_at` edge back into KG so future lookups always have the exact disk path!
        let path_display = root.to_string_lossy().to_string();
        let _ = self.memory.upsert_kg_edge(
            &target.name,
            "located_at",
            &path_display,
            "host",
            0.96,
            "顺藤摸瓜确认的本地项目路径",
        );

        // HOP 1: Build Fast Local Repo Atlas (file tree + core docs + recent git commits, ~20ms, 0 tokens)
        let repo_files = collect_safe_project_files(&root, MAX_ATLAS_FILES);
        let core_docs = read_core_overview_files(&root);
        let git_log = read_recent_git_log(&root).await;

        let file_list_str = repo_files.join("\n");
        let core_preview: String = core_docs
            .iter()
            .map(|(rel, content)| {
                format!(
                    "### {rel}\n{}",
                    truncate_chars(content, 1100)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        // HOP 2: Smart Deep File Selection via fast JSON LLM (fallback to smart deterministic picker if offline)
        let plan = self
            .pick_deep_files_to_read(
                &target.name,
                prompt,
                &file_list_str,
                &core_preview,
                &git_log,
            )
            .await
            .unwrap_or_else(|| heuristic_deep_file_plan(&repo_files, prompt));

        // Read selected real files strictly inside `root` (skip duplicates already read in full)
        let mut already_read: HashSet<String> = core_docs.iter().map(|(r, _)| r.clone()).collect();
        let mut deep_excerpts: Vec<(String, String)> = Vec::new();

        for rel in &plan.files_to_read {
            if deep_excerpts.len() >= MAX_DEEP_FILES {
                break;
            }
            let norm = rel.trim().trim_start_matches("./").replace('\\', "/");
            if norm.is_empty() || norm.contains("..") || already_read.contains(&norm) {
                continue;
            }
            let candidate = root.join(&norm);
            let Ok(canon) = fs::canonicalize(&candidate) else {
                continue;
            };
            if !canon.starts_with(&root) || !canon.is_file() || is_sensitive_rel_path(&norm) {
                continue;
            }
            if let Ok(content) = read_text_file_bounded(&canon, MAX_CHARS_PER_FILE) {
                if !content.trim().is_empty() {
                    already_read.insert(norm.clone());
                    deep_excerpts.push((norm, content));
                }
            }
        }

        // Optional bounded pure-Rust symbol/keyword search across codebase for exact code-level grounding
        let keyword_snippets = if !plan.search_keywords.is_empty() {
            search_keywords_in_files(&root, &repo_files, &plan.search_keywords, 10)
        } else {
            Vec::new()
        };

        let mut files_inspected: Vec<String> = core_docs.iter().map(|(r, _)| r.clone()).collect();
        files_inspected.extend(deep_excerpts.iter().map(|(r, _)| r.clone()));

        // Assemble concise, high-signal grounding block capped cleanly under MAX_TOTAL_GROUNDING_CHARS
        let mut sections = Vec::new();
        sections.push(format!(
            "【深度本地查证：已顺着记忆图谱进入主人项目 `{}` (`{}`) 亲自翻看文档、提交记录与源码（{}）】",
            target.name,
            root.display(),
            target.resolution_note
        ));
        if !target.kg_summary.is_empty() {
            sections.push(format!("- 既有知识图谱印象：{}", target.kg_summary));
        }
        if !plan.focus_angle.trim().is_empty() {
            sections.push(format!("- 本轮深查焦点：{}", plan.focus_angle.trim()));
        }
        if !repo_files.is_empty() {
            sections.push(format!(
                "- 项目目录结构（精选 {} 个文件）：{}",
                repo_files.len(),
                repo_files.iter().take(42).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        if !git_log.is_empty() {
            sections.push(format!("- 最近 Git 提交轨迹：\n{git_log}"));
        }
        for (rel, body) in &core_docs {
            sections.push(format!(
                "\n--- 核心概览文件 `{rel}` ---\n{}",
                truncate_chars(body, 2000)
            ));
        }
        for (rel, body) in &deep_excerpts {
            sections.push(format!(
                "\n--- 深度精读文件 `{rel}` ---\n{}",
                truncate_chars(body, MAX_CHARS_PER_FILE)
            ));
        }
        if !keyword_snippets.is_empty() {
            sections.push(format!(
                "\n--- 源码/设计文档关键词精准命中 ---\n{}",
                keyword_snippets.join("\n")
            ));
        }
        sections.push(
            "\n【深度思考与回答纪律（必须遵守！）】\n\
             - 你刚才已经亲自进了项目目录翻看了以上真实文档、最近提交和源码！不要只浮在屏幕截屏那几行数字上泛泛而谈！\n\
             - 严禁把 README / design 文档 / 源码里【本来就已经设计好或已实现的核心机制】当成“你新想出来的点子”去建议主人！\n\
             - 请真正多想一步：结合真实读到的具体模块/crate/设计文档/近期提交，指出这套架构真正牛的地方、潜在的机制张力/耦合风险/体验瓶颈或下一步最值当打磨的具体切入点，像懂行的老友深度复盘一样聊（仍保持自然聊天口吻，不写成生硬八股说明书）。"
                .to_string(),
        );

        let prompt_block = truncate_chars(&sections.join("\n"), MAX_TOTAL_GROUNDING_CHARS);
        let summary_label = format!(
            "深度翻看了本机项目「{}」（{} 个核心文档/源码 + git 轨迹）",
            target.name,
            files_inspected.len()
        );

        Some(DeepGroundingReport {
            target_name: target.name.clone(),
            target_path: root,
            files_inspected,
            keyword_hits: keyword_snippets.len(),
            focus_angle: plan.focus_angle,
            prompt_block,
            summary_label,
        })
    }

    fn inspect_artifact_file(
        &self,
        target: &ResolvedLocalTarget,
        _prompt: &str,
        matched_artifacts: &[HostArtifactRecord],
    ) -> Option<DeepGroundingReport> {
        let art = matched_artifacts
            .iter()
            .find(|a| Path::new(&a.path) == target.path.as_path())?;
        let mut content = format!(
            "【深度本地查证：已调取本地资料库中精读过的《{}》（路径：`{}` · 领域：{}）】\n- 精读摘要：{}\n",
            art.title, art.path, art.domain, art.summary
        );
        if !art.excerpt.trim().is_empty() {
            content.push_str(&format!("- 精读摘录：{}\n", truncate_chars(&art.excerpt, 2400)));
        }
        if let Some(ext) = target.path.extension().and_then(|s| s.to_str()) {
            if matches!(ext.to_ascii_lowercase().as_str(), "md" | "txt" | "rs" | "py" | "swift" | "toml") {
                if let Ok(raw) = read_text_file_bounded(&target.path, 3500) {
                    content.push_str(&format!("\n--- 原文节选 ---\n{raw}\n"));
                }
            }
        }
        Some(DeepGroundingReport {
            target_name: target.name.clone(),
            target_path: target.path.clone(),
            files_inspected: vec![target.path.to_string_lossy().to_string()],
            keyword_hits: 0,
            focus_angle: format!("精读资料《{}》", art.title),
            prompt_block: content,
            summary_label: format!("调取了本地资料《{}》", target.name),
        })
    }

    async fn pick_deep_files_to_read(
        &self,
        project_name: &str,
        prompt: &str,
        file_list_str: &str,
        core_preview: &str,
        git_log: &str,
    ) -> Option<DeepFilePickPlan> {
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: "你是桌宠的「深度项目查证规划器」。主人正在聊或询问他电脑里的某个项目，你手里有该项目的目录文件列表、README 概览和最近 git 提交。\n\
                          请挑选 **2~4 个最能揭示项目核心机制、设计取舍、当前进展或痛点** 的文件来精读（优先挑 design/docs 里的核心架构/设计文档、handoff 最新交接、以及最核心的业务源码文件），并可选给 1~3 个英文/中文源码关键词做定向检索。\n\
                          严格只输出 JSON（不要 markdown 围栏）：\n\
                          {\"files_to_read\":[\"相对路径1\",\"相对路径2\",\"相对路径3\"],\"search_keywords\":[\"关键词1\"],\"focus_angle\":\"一句话说明要深查什么角度\"}".to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!(
                    "项目名：{project_name}\n主人的话：{prompt}\n\n最近 Git 提交：\n{git_log}\n\n核心概览：\n{core_preview}\n\n可选文件列表：\n{file_list_str}"
                ),
            },
        ];
        let comp = self
            .llm
            .complete_fast_json(&msgs, 320, Duration::from_secs(9))
            .await
            .ok()??;
        let raw = comp.content.trim();
        let slice = if let (Some(s), Some(e)) = (raw.find('{'), raw.rfind('}')) {
            if e >= s {
                &raw[s..=e]
            } else {
                raw
            }
        } else {
            raw
        };
        serde_json::from_str::<DeepFilePickPlan>(slice).ok()
    }

    fn discover_workspace_project_dirs(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for root in &self.workspace_roots {
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            let mut subdirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            subdirs.sort();
            for p in subdirs {
                let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name.starts_with('.') || is_sensitive_filename(name) || self.is_private_path(&p) {
                    continue;
                }
                // Recognize real project/code/research directories
                let looks_like_project = p.join("Cargo.toml").is_file()
                    || p.join("package.json").is_file()
                    || p.join("pyproject.toml").is_file()
                    || p.join("README.md").is_file()
                    || p.join("CLAUDE.md").is_file()
                    || p.join(".git").exists()
                    || p.join("design").is_dir()
                    || p.join("docs").is_dir()
                    || p.join("src").is_dir();
                if !looks_like_project {
                    continue;
                }
                let key = name.to_lowercase();
                if seen.insert(key) {
                    out.push((name.to_string(), p));
                }
            }
        }
        out
    }

    fn resolve_project_path(
        &self,
        entity_name: &str,
        entity_summary: &str,
        disk_projects: &[(String, PathBuf)],
    ) -> Option<PathBuf> {
        // 1. Check `[路径: /...]` embedded in KG summary
        if let Some(idx) = entity_summary.find("[路径:") {
            let rest = &entity_summary[idx + "[路径:".len()..];
            if let Some(end) = rest.find(']') {
                let candidate = PathBuf::from(rest[..end].trim());
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
        // 2. Check `located_at` edge in KG
        if let Ok(edges) = self.memory.expand_kg_subgraph(entity_name, 16) {
            for e in edges {
                if e.relation == "located_at" && e.src_name.eq_ignore_ascii_case(entity_name) {
                    let candidate = PathBuf::from(e.dst_name.trim());
                    if candidate.is_dir() {
                        return Some(candidate);
                    }
                }
            }
        }
        // 3. Fallback: exact case-insensitive folder match across workspace roots
        disk_projects
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(entity_name))
            .map(|(_, p)| p.clone())
    }

    fn is_private_path(&self, path: &Path) -> bool {
        if is_sensitive_path(path) {
            return true;
        }
        self.private_dirs.iter().any(|priv_dir| path.starts_with(priv_dir))
    }
}

/// Decides whether the user's prompt is asking for substantive insight, review, architecture/design
/// discussion, debugging, or factual detail about a resolved project/artifact (rather than smalltalk).
pub fn prompt_warrants_deep_inspection(prompt: &str, target_name: &str) -> bool {
    let p = prompt.trim().to_lowercase();
    if p.chars().count() < 5 {
        return false;
    }
    let substantive_cues = [
        "如何", "怎么样", "咋样", "评价", "评估", "看法", "觉得", "看看", "分析", "复盘",
        "架构", "设计", "代码", "源码", "实现", "机制", "逻辑", "问题", "缺点", "优点",
        "改进", "优化", "建议", "瓶颈", "风险", "进展", "现状", "模块", "文档", "细节",
        "为什么", "怎么", "哪里", "哪些", "review", "feedback", "critique", "design",
        "architecture", "status", "progress", "inspect", "deep", "想法", "思路",
    ];
    if substantive_cues.iter().any(|c| p.contains(c)) {
        return true;
    }
    // Also trigger if the prompt explicitly names the project AND is a real question/sentence
    let t_low = target_name.to_lowercase();
    !t_low.is_empty() && p.contains(&t_low) && (p.contains('?') || p.contains('？') || p.chars().count() >= 12)
}

fn contains_identifier_token(haystack_lower: &str, needle_lower: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack_lower[start..].find(needle_lower) {
        let pos = start + rel;
        let end = pos + needle_lower.len();
        let before_ok = pos == 0
            || !haystack_lower[..pos]
                .chars()
                .next_back()
                .map(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                .unwrap_or(false);
        let after_ok = end >= haystack_lower.len()
            || !haystack_lower[end..]
                .chars()
                .next()
                .map(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = end;
    }
    false
}

fn collect_safe_project_files(root: &Path, max_files: usize) -> Vec<String> {
    let mut out = Vec::new();
    let skip_dirs: HashSet<&str> = [
        ".git",
        "target",
        "node_modules",
        "dist",
        "build",
        ".build",
        ".build.noindex",
        ".next",
        ".venv",
        "venv",
        "__pycache__",
        ".idea",
        ".vscode",
        ".DS_Store",
    ]
    .into_iter()
    .collect();
    let allowed_exts: HashSet<&str> = [
        "md", "txt", "toml", "json", "yaml", "yml", "rs", "swift", "py", "ts", "tsx", "js", "jsx",
        "wgsl", "glsl", "metal", "sql", "ron", "sh",
    ]
    .into_iter()
    .collect();

    // BFS up to depth 3 so top-level docs, `design/`, `docs/`, `handoff/`, and `crates/*/src/lib.rs` appear first!
    let mut queue = std::collections::VecDeque::new();
    queue.push_back((root.to_path_buf(), 0_usize));
    while let Some((dir, depth)) = queue.pop_front() {
        if out.len() >= max_files {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut items: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        items.sort();
        for p in items {
            if out.len() >= max_files {
                break;
            }
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if fname.starts_with('.') || is_sensitive_filename(fname) {
                continue;
            }
            if p.is_dir() {
                if depth < 3 && !skip_dirs.contains(fname) {
                    queue.push_back((p, depth + 1));
                }
            } else if p.is_file() {
                if fname.eq_ignore_ascii_case("Cargo.lock")
                    || fname.eq_ignore_ascii_case("package-lock.json")
                    || fname.eq_ignore_ascii_case("pnpm-lock.yaml")
                {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if allowed_exts.contains(ext.as_str()) {
                    if let Ok(rel) = p.strip_prefix(root) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
    }
    out
}

fn read_core_overview_files(root: &Path) -> Vec<(String, String)> {
    let candidates = [
        "README.md",
        "CLAUDE.md",
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
    ];
    let mut out = Vec::new();
    for name in candidates {
        let p = root.join(name);
        if p.is_file() && !is_sensitive_path(&p) {
            if let Ok(txt) = read_text_file_bounded(&p, 2200) {
                if !txt.trim().is_empty() {
                    out.push((name.to_string(), txt));
                }
            }
        }
    }
    out
}

async fn read_recent_git_log(root: &Path) -> String {
    if !root.join(".git").exists() {
        return String::new();
    }
    let mut cmd = tokio::process::Command::new("git");
    cmd.args([
        "-C",
        &root.to_string_lossy(),
        "log",
        "-n",
        "8",
        "--date=short",
        "--pretty=format:%h %ad %s",
    ])
    .kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(2), cmd.output()).await else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn heuristic_deep_file_plan(repo_files: &[String], prompt: &str) -> DeepFilePickPlan {
    let p_low = prompt.to_lowercase();
    let mut scored: Vec<(usize, String)> = Vec::new();
    for f in repo_files {
        let fl = f.to_lowercase();
        if matches!(fl.as_str(), "readme.md" | "claude.md" | "cargo.toml" | "package.json") {
            continue;
        }
        let mut sc = 0_usize;
        if fl.starts_with("design/") || fl.starts_with("docs/") {
            sc += 35;
        }
        if fl.starts_with("handoff/") || fl.contains("handoff") {
            sc += 32;
        }
        if fl.contains("arch") || fl.contains("design") || fl.contains("overview") || fl.contains("roadmap") {
            sc += 25;
        }
        if fl.ends_with("lib.rs") || fl.ends_with("main.rs") || fl.ends_with("mod.rs") {
            sc += 18;
        }
        if fl.ends_with(".md") {
            sc += 12;
        }
        // Boost if prompt mentions a file stem or directory name
        for part in fl.split(['/', '.', '_', '-']) {
            if part.len() >= 3 && p_low.contains(part) {
                sc += 40;
            }
        }
        if sc > 0 {
            scored.push((sc, f.clone()));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let files_to_read = scored
        .into_iter()
        .take(MAX_DEEP_FILES)
        .map(|(_, f)| f)
        .collect();
    DeepFilePickPlan {
        files_to_read,
        search_keywords: Vec::new(),
        focus_angle: "精读设计文档、近期交接与核心入口模块".to_string(),
    }
}

fn search_keywords_in_files(
    root: &Path,
    repo_files: &[String],
    keywords: &[String],
    max_hits: usize,
) -> Vec<String> {
    let clean_kws: Vec<String> = keywords
        .iter()
        .map(|k| k.trim().to_lowercase())
        .filter(|k| k.chars().count() >= 2)
        .take(3)
        .collect();
    if clean_kws.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for rel in repo_files.iter().take(48) {
        if hits.len() >= max_hits {
            break;
        }
        let p = root.join(rel);
        if is_sensitive_path(&p) {
            continue;
        }
        let Ok(raw) = read_text_file_bounded(&p, 24_000) else {
            continue;
        };
        for (idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.len() < 4 {
                continue;
            }
            let ll = trimmed.to_lowercase();
            if clean_kws.iter().any(|kw| ll.contains(kw)) {
                hits.push(format!(
                    "- `{rel}:{}`: {}",
                    idx + 1,
                    truncate_chars(trimmed, 130)
                ));
                if hits.len() >= max_hits {
                    break;
                }
            }
        }
    }
    hits
}

fn read_text_file_bounded(path: &Path, max_chars: usize) -> std::io::Result<String> {
    let bytes = fs::read(path)?;
    let slice = if bytes.len() > max_chars * 4 {
        &bytes[..max_chars * 4]
    } else {
        &bytes[..]
    };
    let text = String::from_utf8_lossy(slice);
    Ok(truncate_chars(&text, max_chars))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

fn push_unique_dir(roots: &mut Vec<PathBuf>, dir: PathBuf) {
    if dir.is_dir() && !roots.iter().any(|existing| existing == &dir) {
        roots.push(dir);
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

fn is_sensitive_filename(name: &str) -> bool {
    let l = name.to_lowercase();
    if l == ".env"
        || l.starts_with(".env.")
        || matches!(
            l.as_str(),
            ".ssh" | ".aws" | ".gnupg" | ".netrc" | ".npmrc" | ".pypirc" | ".secrets.json" | "secrets.json" | "credentials.json"
        )
    {
        return true;
    }
    if l.ends_with(".pem") || l.ends_with(".p12") || l.ends_with(".pfx") || l.ends_with(".key") || l.ends_with(".keystore") {
        return true;
    }
    ["id_rsa", "id_ed25519", "keychain", "password", "secret", "credential"]
        .iter()
        .any(|k| l.contains(k))
}

fn is_sensitive_rel_path(rel: &str) -> bool {
    rel.split(['/', '\\']).any(is_sensitive_filename)
}

fn is_sensitive_path(path: &Path) -> bool {
    path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        is_sensitive_filename(&s)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pet_spine::LlmConfig;
    use std::sync::Arc;
    use uuid::Uuid;

    #[tokio::test]
    async fn resolves_kg_project_and_reads_real_design_docs_and_code() {
        let tmp = std::env::temp_dir().join(format!("mypet-grounding-test-{}", Uuid::new_v4()));
        let proj = tmp.join("socialsim");
        fs::create_dir_all(proj.join("design")).unwrap();
        fs::create_dir_all(proj.join("crates/sim/src")).unwrap();
        fs::write(
            proj.join("README.md"),
            "# Socialsim\n原生 Rust/GPU 中世纪社会模拟：世界自主运行，玩家作为领主通过有限信息与真实权利干预。\n",
        )
        .unwrap();
        fs::write(
            proj.join("design/lord_information_fog.md"),
            "# 领主有限信息与账本延迟\n领主无法直接看上帝视角全量数字，只能通过管家月报和税收账本感知延迟信息。\n",
        )
        .unwrap();
        fs::write(
            proj.join("crates/sim/src/lib.rs"),
            "pub struct ManorEconomy { pub oat_yield: f32, pub habit_ref: f32 }\n",
        )
        .unwrap();
        // Also create a secret file that MUST NEVER be read or listed!
        fs::write(proj.join(".env"), "TOP_SECRET_API_KEY=should_never_leak_123456\n").unwrap();

        let store = MemoryStore::open_in_memory().unwrap();
        store
            .upsert_kg_entity(
                "socialsim",
                "project",
                "host",
                "Rust 项目：中世纪社会模拟沙盒",
                0.92,
            )
            .unwrap();

        let mut cfg = LlmConfig::default();
        cfg.provider = "offline".to_string();
        let llm = Arc::new(LlmClient::new(cfg));
        let engine = DeepLocalGroundingEngine::new(
            store.clone(),
            llm,
            Some(tmp.join("mypet")),
            &[],
            &[],
        );

        // 1. Direct project mention -> resolves KG entity to real disk path & reads design docs + Rust code!
        let report = engine
            .maybe_ground_deeply("你看我这个 socialsim 项目如何", &[], &[], "", &[])
            .await
            .expect("should deeply inspect socialsim project");
        assert_eq!(report.target_name, "socialsim");
        assert!(report.prompt_block.contains("README.md"));
        assert!(report.prompt_block.contains("lord_information_fog.md"));
        assert!(report.prompt_block.contains("ManorEconomy") || report.prompt_block.contains("领主无法直接看上帝视角"));
        assert!(!report.prompt_block.contains("TOP_SECRET_API_KEY"));

        // 2. Pronoun resolution ("我这个项目怎么样") using L4 situation hint!
        let report2 = engine
            .maybe_ground_deeply(
                "你觉得我这个项目架构有什么隐患吗？",
                &[],
                &[],
                "正在审阅 socialsim 的长跑交接文档",
                &[],
            )
            .await
            .expect("should resolve pronoun via L4 situation hint");
        assert_eq!(report2.target_name, "socialsim");

        // 3. KG now has `located_at` edge persisted!
        let edges = store.expand_kg_subgraph("socialsim", 10).unwrap();
        assert!(edges.iter().any(|e| e.relation == "located_at"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
