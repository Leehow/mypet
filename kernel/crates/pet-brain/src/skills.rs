//! Claude/Antigravity-compatible Agent Skills registry with progressive disclosure
//! and TypeSafe Jev / LLM skill-routing support.
//!
//! Built-in native skills work out of the box with zero external setup, while custom
//! Markdown skills dropped under `~/.pet/workbench/skills/*/SKILL.md` or
//! `~/.pet/workbench/skills/*.md` are discovered dynamically on each call (hot reload).
//! Only lightweight YAML frontmatter metadata is loaded during listing/routing; the full
//! Markdown instruction body is read lazily only when a custom skill is actually matched.

use crate::jev::{JevClient, SkillSelectionResult};
use anyhow::{bail, Context, Result};
use pet_limbs::SearchEngine;
use pet_spine::PetPaths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Maximum character length loaded from a custom `SKILL.md` instruction body.
const MAX_SKILL_BODY_CHARS: usize = 3500;
/// Maximum stdout/stderr chars captured from a custom skill script execution.
const MAX_SKILL_EXEC_OUTPUT_CHARS: usize = 6000;

/// Minimum `needed_prob` required from `JevClient::select_skill` to activate a skill.
const SKILL_ACTIVATION_THRESHOLD: f64 = 0.52;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillKind {
    BuiltinWebSearch,
    BuiltinAcademicSearch,
    BuiltinTechRadar,
    BuiltinWikiLookup,
    CustomMarkdown { path: PathBuf },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkillSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub triggers: Vec<String>,
    /// Optional relative script entrypoint inside the skill folder (e.g. `scripts/run.py` or `scripts/run.sh`)
    #[serde(default)]
    pub entrypoint: Option<String>,
    /// Optional list of environment variable / secret names required or supported by this skill
    #[serde(default)]
    pub env_keys: Vec<String>,
    pub kind: SkillKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveSkillRequest {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub triggers: Vec<String>,
    pub instructions_markdown: String,
    #[serde(default)]
    pub entrypoint: Option<String>,
    #[serde(default)]
    pub script_content: Option<String>,
    #[serde(default)]
    pub env_keys: Vec<String>,
    #[serde(default)]
    pub secrets_to_save: HashMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedSkillOutcome {
    pub spec: SkillSpec,
    pub skill_md_path: PathBuf,
    pub script_path: Option<PathBuf>,
    pub saved_secret_keys: Vec<String>,
    pub syntax_checked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkillExecOutput {
    pub success: bool,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub script_path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillAuthoringIntent {
    ListSkills,
    DeleteSkill { target_hint: String },
    CreateOrUpdateSkill,
}

#[derive(Clone, Debug)]
pub struct SkillRegistry {
    paths: PetPaths,
}

impl SkillRegistry {
    pub fn new(paths: PetPaths) -> Self {
        Self { paths }
    }

    /// Returns all available skills: the 4 built-in native skills plus any valid custom
    /// Markdown skills discovered dynamically in `workbench/skills/`.
    pub fn list_skills(&self) -> Vec<SkillSpec> {
        let mut skills = builtin_skills();
        let mut seen_ids: HashSet<String> = skills.iter().map(|s| s.id.clone()).collect();

        let skills_dir = self.paths.workbench_skills_dir();
        for (md_path, fallback_slug) in discover_skill_markdown_files(&skills_dir) {
            let Ok(raw) = fs::read_to_string(&md_path) else {
                tracing::debug!(path = ?md_path, "skipping unreadable custom skill file");
                continue;
            };
            if raw.trim().is_empty() {
                continue;
            }

            let spec = build_custom_skill_spec(&md_path, &fallback_slug, &raw);

            if seen_ids.contains(&spec.id) {
                tracing::warn!(
                    id = %spec.id,
                    path = ?md_path,
                    "skipping custom skill whose id collides with a built-in or already-loaded skill"
                );
                continue;
            }

            seen_ids.insert(spec.id.clone());
            skills.push(spec);
        }

        skills
    }

    /// Returns lightweight `(skill_id, "name: description")` pairs for System-1 skill routing.
    pub fn routing_candidates(&self) -> Vec<(String, String)> {
        self.list_skills()
            .into_iter()
            .map(|spec| (spec.id, format!("{}: {}", spec.name, spec.description)))
            .collect()
    }

    /// Progressive disclosure: reads and returns the Markdown instruction body for a matched
    /// custom skill (with YAML frontmatter stripped and length capped cleanly at ~3500 chars).
    /// Returns `None` for built-in skills or unreadable/empty files.
    pub fn load_custom_skill_instructions(&self, spec: &SkillSpec) -> Option<String> {
        let SkillKind::CustomMarkdown { path } = &spec.kind else {
            return None;
        };

        let raw = fs::read_to_string(path).ok()?;
        let (_, body) = split_frontmatter(&raw);
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return None;
        }

        Some(truncate_chars(trimmed, MAX_SKILL_BODY_CHARS))
    }

    /// Routes a user prompt against all built-in + dynamically discovered skills via `JevClient`.
    /// Returns `Some((matched_spec, sel))` only when `sel.skill_id` matches a registered skill
    /// and `sel.needed_prob >= 0.52`.
    pub async fn route_prompt(
        &self,
        prompt: &str,
        jev: &JevClient,
    ) -> Option<(SkillSpec, SkillSelectionResult)> {
        let skills = self.list_skills();
        let candidates: Vec<(String, String)> = skills
            .iter()
            .map(|spec| {
                (
                    spec.id.clone(),
                    format!("{}: {}", spec.name, spec.description),
                )
            })
            .collect();

        let sel = jev.select_skill(prompt, &candidates).await;
        if sel.needed_prob < SKILL_ACTIVATION_THRESHOLD {
            return None;
        }

        let target_id = sel.skill_id.as_deref()?;
        let matched = skills.into_iter().find(|s| s.id == target_id)?;
        Some((matched, sel))
    }

    /// Maps a built-in search skill kind to its preferred `SearchEngine`.
    pub fn search_engine_for_skill(kind: &SkillKind) -> Option<SearchEngine> {
        match kind {
            SkillKind::BuiltinWebSearch => Some(SearchEngine::Auto),
            SkillKind::BuiltinAcademicSearch => Some(SearchEngine::Arxiv),
            SkillKind::BuiltinTechRadar => Some(SearchEngine::HackerNews),
            SkillKind::BuiltinWikiLookup => Some(SearchEngine::Wikipedia),
            SkillKind::CustomMarkdown { .. } => None,
        }
    }

    pub fn skills_dir(&self) -> PathBuf {
        self.paths.workbench_skills_dir()
    }

    pub fn secrets_file_path(&self) -> PathBuf {
        self.paths.workbench_skills_dir().join(".secrets.json")
    }

    /// Loads the local skill secret vault (`~/.pet/workbench/skills/.secrets.json`).
    pub fn load_secrets_map(&self) -> BTreeMap<String, String> {
        let path = self.secrets_file_path();
        let Ok(raw) = fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        serde_json::from_str::<BTreeMap<String, String>>(&raw).unwrap_or_default()
    }

    /// Lists only the configured secret KEY NAMES (never returns secret values!).
    pub fn list_secret_keys(&self) -> Vec<String> {
        self.load_secrets_map().into_keys().collect()
    }

    /// Persists a secret env var into `~/.pet/workbench/skills/.secrets.json` with strict `0600` permissions.
    pub fn set_skill_secret(&self, raw_key: &str, raw_value: &str) -> Result<String> {
        let key = sanitize_env_key(raw_key);
        if key.is_empty() {
            bail!("invalid secret env key name: `{raw_key}`");
        }
        let val = raw_value.trim();
        if val.is_empty() {
            bail!("secret value for `{key}` cannot be empty");
        }
        let skills_dir = self.paths.workbench_skills_dir();
        fs::create_dir_all(&skills_dir).context("create workbench/skills dir")?;
        let mut map = self.load_secrets_map();
        map.insert(key.clone(), val.to_string());
        let json = serde_json::to_string_pretty(&map).context("serialize skill secrets")?;
        let path = self.secrets_file_path();
        fs::write(&path, json).with_context(|| format!("write {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(key)
    }

    /// Scrubs any stored secret value (length >= 8) from text so keys NEVER leak into logs, memory DB, or chat replies.
    pub fn scrub_secrets(&self, text: &str) -> String {
        let secrets = self.load_secrets_map();
        if secrets.is_empty() || text.is_empty() {
            return text.to_string();
        }
        let mut out = text.to_string();
        for val in secrets.values() {
            let trimmed = val.trim();
            if trimmed.len() >= 8 && out.contains(trimmed) {
                out = out.replace(trimmed, "[已安全存入本机密钥库]");
            }
        }
        out
    }

    /// Creates or updates a persistent custom skill under `~/.pet/workbench/skills/<id>/`:
    /// - Writes standard `SKILL.md` with YAML frontmatter (`id`, `name`, `description`, `triggers`, `entrypoint`, `env_keys`)
    /// - Optionally writes an executable script under `scripts/` (`chmod 755`) and syntax-checks it (`python3 -m py_compile` / `bash -n`)
    /// - Securely stores any supplied API keys into `~/.pet/workbench/skills/.secrets.json` (`chmod 600`) and scrubs them from `SKILL.md` & scripts!
    pub fn save_custom_skill(&self, req: SaveSkillRequest) -> Result<SavedSkillOutcome> {
        let skills_dir = self.paths.workbench_skills_dir();
        fs::create_dir_all(&skills_dir).context("create workbench/skills dir")?;

        // 1. Save any supplied secrets FIRST so we can scrub their raw values from SKILL.md & scripts!
        let mut saved_secret_keys = Vec::new();
        for (k, v) in &req.secrets_to_save {
            if !k.trim().is_empty() && !v.trim().is_empty() {
                if let Ok(clean_key) = self.set_skill_secret(k, v) {
                    saved_secret_keys.push(clean_key);
                }
            }
        }
        saved_secret_keys.sort();
        saved_secret_keys.dedup();

        // 2. Resolve safe non-colliding skill ID
        let builtin_ids: HashSet<String> = builtin_skills().into_iter().map(|s| s.id).collect();
        let mut skill_id = resolve_skill_id(
            (!req.id.trim().is_empty()).then_some(req.id.as_str()),
            &req.id,
            (!req.name.trim().is_empty()).then_some(req.name.as_str()),
        );
        if builtin_ids.contains(&skill_id) {
            skill_id = format!("custom-{skill_id}");
        }

        let skill_dir = skills_dir.join(&skill_id);
        fs::create_dir_all(&skill_dir)
            .with_context(|| format!("create skill dir {}", skill_dir.display()))?;

        // 3. Optional executable script under `<skill_dir>/scripts/`
        let mut final_entrypoint: Option<String> = None;
        let mut written_script_path: Option<PathBuf> = None;
        let mut syntax_checked = false;

        if let Some(raw_script) = req.script_content.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let clean_script = self.scrub_secrets(raw_script);
            let rel_entry = sanitize_relative_entrypoint(
                req.entrypoint.as_deref().unwrap_or("scripts/run.py"),
            )?;
            let script_path = skill_dir.join(&rel_entry);
            if let Some(parent) = script_path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("create script parent {}", parent.display()))?;
            }
            fs::write(&script_path, &clean_script)
                .with_context(|| format!("write skill script {}", script_path.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
            }
            validate_skill_script_syntax(&script_path)?;
            syntax_checked = true;
            final_entrypoint = Some(rel_entry);
            written_script_path = Some(script_path);
        } else if let Some(ep) = req.entrypoint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(rel_entry) = sanitize_relative_entrypoint(ep) {
                if skill_dir.join(&rel_entry).is_file() {
                    final_entrypoint = Some(rel_entry);
                }
            }
        }

        // 4. Merge env_keys + newly saved secret keys
        let mut env_keys: Vec<String> = req
            .env_keys
            .iter()
            .map(|k| sanitize_env_key(k))
            .filter(|k| !k.is_empty())
            .collect();
        for k in &saved_secret_keys {
            if !env_keys.contains(k) {
                env_keys.push(k.clone());
            }
        }

        // 5. Render clean standard SKILL.md (with secrets strictly scrubbed!)
        let clean_name = if req.name.trim().is_empty() {
            skill_id.clone()
        } else {
            self.scrub_secrets(req.name.trim())
        };
        let clean_desc = if req.description.trim().is_empty() {
            format!("DaFeiYu custom skill: {clean_name}")
        } else {
            self.scrub_secrets(req.description.trim())
        };
        let mut triggers: Vec<String> = req
            .triggers
            .into_iter()
            .map(|t| self.scrub_secrets(t.trim()))
            .filter(|t| !t.is_empty())
            .collect();
        if triggers.is_empty() {
            triggers.push(skill_id.clone());
            if clean_name != skill_id {
                triggers.push(clean_name.clone());
            }
        }
        let clean_body = self.scrub_secrets(req.instructions_markdown.trim());
        let skill_md_text = render_skill_markdown(
            &skill_id,
            &clean_name,
            &clean_desc,
            &triggers,
            final_entrypoint.as_deref(),
            &env_keys,
            &clean_body,
        );
        let skill_md_path = skill_dir.join("SKILL.md");
        fs::write(&skill_md_path, &skill_md_text)
            .with_context(|| format!("write {}", skill_md_path.display()))?;

        let spec = build_custom_skill_spec(&skill_md_path, &skill_id, &skill_md_text);
        Ok(SavedSkillOutcome {
            spec,
            skill_md_path,
            script_path: written_script_path,
            saved_secret_keys,
            syntax_checked,
        })
    }

    /// Deletes a custom skill by ID or name (never touches built-in skills).
    pub fn delete_custom_skill(&self, raw_id_or_name: &str) -> Result<Option<String>> {
        let needle = raw_id_or_name.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(None);
        }
        let target = self.list_skills().into_iter().find(|s| {
            matches!(s.kind, SkillKind::CustomMarkdown { .. })
                && (s.id.to_lowercase() == needle
                    || s.name.to_lowercase() == needle
                    || s.id.to_lowercase().contains(&needle)
                    || s.name.to_lowercase().contains(&needle))
        });
        let Some(spec) = target else {
            return Ok(None);
        };
        let SkillKind::CustomMarkdown { path } = &spec.kind else {
            return Ok(None);
        };
        let skills_dir = self.paths.workbench_skills_dir();
        let canonical_root = fs::canonicalize(&skills_dir).unwrap_or(skills_dir.clone());
        let canonical_file = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        if !canonical_file.starts_with(&canonical_root) {
            bail!("refusing to delete skill outside workbench/skills directory");
        }
        if let Some(parent) = canonical_file.parent() {
            if parent != canonical_root && parent.starts_with(&canonical_root) {
                fs::remove_dir_all(parent)
                    .with_context(|| format!("remove skill dir {}", parent.display()))?;
            } else {
                fs::remove_file(&canonical_file)
                    .with_context(|| format!("remove skill file {}", canonical_file.display()))?;
            }
        }
        Ok(Some(spec.id))
    }

    /// Deterministic fast trigger/ID/name matcher for custom skills so newly authored skills
    /// activate immediately even before or alongside Jev/LLM routing.
    pub fn match_custom_skill_by_triggers(&self, prompt: &str) -> Option<SkillSpec> {
        let p = prompt.trim().to_lowercase();
        if p.is_empty() {
            return None;
        }
        let mut best: Option<(usize, SkillSpec)> = None;
        for spec in self.list_skills() {
            if !matches!(spec.kind, SkillKind::CustomMarkdown { .. }) {
                continue;
            }
            let mut score: usize = 0;
            let id_l = spec.id.to_lowercase();
            let id_space = id_l.replace(['-', '_'], " ");
            let name_l = spec.name.to_lowercase();
            if p.contains(&id_l) || (!id_space.is_empty() && p.contains(&id_space)) {
                score += 12;
            }
            if name_l.chars().count() >= 2 && p.contains(&name_l) {
                score += 10;
            }
            for trig in &spec.triggers {
                let tl = trig.trim().to_lowercase();
                if tl.chars().count() >= 2 && p.contains(&tl) {
                    score += 5 + tl.chars().count().min(6);
                }
            }
            if score >= 7 {
                let replace = best.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true);
                if replace {
                    best = Some((score, spec));
                }
            }
        }
        best.map(|(_, s)| s)
    }

    /// Executes a custom skill's declared script entrypoint (`scripts/run.py` or `scripts/run.sh`)
    /// with stored vault secrets injected safely into environment variables and scrubbed from output.
    pub async fn run_custom_skill_script(
        &self,
        spec: &SkillSpec,
        query: &str,
        args_json: Option<&str>,
        timeout: Duration,
    ) -> Result<SkillExecOutput> {
        let SkillKind::CustomMarkdown { path } = &spec.kind else {
            bail!("built-in skill `{}` has no custom script entrypoint", spec.id);
        };
        let Some(entry_rel) = spec.entrypoint.as_deref().filter(|s| !s.trim().is_empty()) else {
            bail!("custom skill `{}` has no script entrypoint", spec.id);
        };
        let safe_rel = sanitize_relative_entrypoint(entry_rel)?;
        let skill_dir = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("skill path has no parent dir"))?;
        let canonical_dir = fs::canonicalize(skill_dir)
            .with_context(|| format!("canonicalize skill dir {}", skill_dir.display()))?;
        let candidate = skill_dir.join(&safe_rel);
        let canonical_script = fs::canonicalize(&candidate)
            .with_context(|| format!("resolve script entrypoint {}", candidate.display()))?;
        if !canonical_script.starts_with(&canonical_dir) {
            bail!("script entrypoint escapes skill directory");
        }

        let ext = canonical_script
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let (program, mut args): (&str, Vec<String>) = match ext.as_str() {
            "py" => ("python3", vec![canonical_script.to_string_lossy().to_string()]),
            "sh" | "bash" => ("/bin/bash", vec![canonical_script.to_string_lossy().to_string()]),
            "zsh" => ("/bin/zsh", vec![canonical_script.to_string_lossy().to_string()]),
            "js" | "mjs" => ("node", vec![canonical_script.to_string_lossy().to_string()]),
            _ => bail!("unsupported skill script extension `.{ext}` (use .py, .sh, .zsh, or .js)"),
        };
        args.push(query.to_string());

        let mut cmd = tokio::process::Command::new(program);
        cmd.args(&args)
            .current_dir(&canonical_dir)
            .kill_on_drop(true)
            .env("PET_SKILL_ID", &spec.id)
            .env("PET_SKILL_DIR", canonical_dir.to_string_lossy().as_ref())
            .env("PET_SKILL_QUERY", query)
            .env("PYTHONUNBUFFERED", "1");

        if let Some(aj) = args_json {
            cmd.env("PET_SKILL_ARGS_JSON", aj);
        }
        // Enrich macOS PATH so homebrew / uv / python3 / node work cleanly when launched from .app
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        let enriched_path = format!(
            "{home}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:{cur_path}"
        );
        cmd.env("PATH", enriched_path);

        // Inject stored secrets from local 0600 vault
        let secrets = self.load_secrets_map();
        if spec.env_keys.is_empty() {
            for (k, v) in &secrets {
                cmd.env(k, v);
            }
        } else {
            for k in &spec.env_keys {
                if let Some(v) = secrets.get(k) {
                    cmd.env(k, v);
                }
            }
        }

        let started = std::time::Instant::now();
        let output = tokio::time::timeout(timeout, cmd.output())
            .await
            .map_err(|_| anyhow::anyhow!("skill script timed out after {}s", timeout.as_secs()))?
            .with_context(|| format!("failed to spawn `{program}` for skill `{}`", spec.id))?;
        let duration_ms = started.elapsed().as_millis() as u64;

        let raw_stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let raw_stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let clean_stdout = truncate_chars(self.scrub_secrets(raw_stdout.trim()).as_str(), MAX_SKILL_EXEC_OUTPUT_CHARS);
        let clean_stderr = truncate_chars(self.scrub_secrets(raw_stderr.trim()).as_str(), 1500);
        let exit_code = output.status.code().unwrap_or(-1);

        Ok(SkillExecOutput {
            success: output.status.success(),
            exit_code,
            stdout: clean_stdout,
            stderr: clean_stderr,
            duration_ms,
            script_path: canonical_script,
        })
    }
}

/// Detects whether the user is asking DaFeiYu to create, save, update, list, or delete a Skill.
pub fn detect_skill_authoring_intent(prompt: &str) -> Option<SkillAuthoringIntent> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let mentions_skill = lower.contains("skill") || lower.contains("技能");
    if !mentions_skill {
        return None;
    }

    // 1. Delete skill intent
    let delete_verbs = ["删掉", "删除", "移除", "卸载", "delete ", "remove "];
    if delete_verbs.iter().any(|v| lower.contains(v)) {
        return Some(SkillAuthoringIntent::DeleteSkill {
            target_hint: trimmed.to_string(),
        });
    }

    // 2. List / inspect skills intent
    let list_cues = [
        "有哪些skill",
        "有哪些 skill",
        "有哪些技能",
        "列出skill",
        "列出 skill",
        "列出技能",
        "看看你的skill",
        "看看你的 skill",
        "看看你存的skill",
        "看看你存的 skill",
        "看看你存的技能",
        "你现在有几个skill",
        "你现在有哪些技能",
        "list skills",
        "show skills",
    ];
    if list_cues.iter().any(|c| lower.contains(c)) {
        return Some(SkillAuthoringIntent::ListSkills);
    }

    // 3. Create / Save / Persist / Update skill intent
    let create_verbs = [
        "建一个",
        "建个",
        "新建",
        "创建",
        "做一个",
        "做个",
        "写一个",
        "写个",
        "写成",
        "做成",
        "存成",
        "保存成",
        "保存为",
        "落盘",
        "存下来",
        "存进",
        "写进",
        "更新",
        "改一下",
        "封装成",
        "打包成",
        "给我做",
        "帮我做",
        "帮我写",
        "帮我建",
        "自己做",
        "自己建",
        "create a skill",
        "build a skill",
        "save as a skill",
        "make a skill",
        "write a skill",
    ];
    let has_create_verb = create_verbs.iter().any(|v| lower.contains(v));
    let has_key_or_api_with_skill = (lower.contains("api")
        || lower.contains("key")
        || lower.contains("密钥")
        || lower.contains("脚本")
        || lower.contains("endpoint")
        || lower.contains("semantic scholar"))
        && (lower.contains("存")
            || lower.contains("写")
            || lower.contains("建")
            || lower.contains("做")
            || lower.contains("改")
            || lower.contains("加"));
    if has_create_verb || has_key_or_api_with_skill {
        return Some(SkillAuthoringIntent::CreateOrUpdateSkill);
    }

    None
}

fn sanitize_env_key(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn sanitize_relative_entrypoint(raw: &str) -> Result<String> {
    let norm = raw.trim().replace('\\', "/");
    let stripped = norm.trim_start_matches("./");
    if stripped.is_empty()
        || stripped.starts_with('/')
        || stripped.contains("..")
        || stripped.contains('\0')
    {
        bail!("invalid skill entrypoint path: `{raw}`");
    }
    let rel = if stripped.contains('/') {
        stripped.to_string()
    } else {
        format!("scripts/{stripped}")
    };
    if !rel.starts_with("scripts/") {
        bail!("skill script entrypoint must live under `scripts/`: `{rel}`");
    }
    Ok(rel)
}

fn validate_skill_script_syntax(path: &Path) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let status = match ext.as_str() {
        "py" => std::process::Command::new("python3")
            .args(["-m", "py_compile", &path.to_string_lossy()])
            .output()
            .context("run python3 -m py_compile")?,
        "sh" | "bash" => std::process::Command::new("/bin/bash")
            .args(["-n", &path.to_string_lossy()])
            .output()
            .context("run bash -n")?,
        _ => return Ok(()),
    };
    if !status.status.success() {
        let stderr = String::from_utf8_lossy(&status.stderr).trim().to_string();
        bail!("skill script syntax check failed: {stderr}");
    }
    Ok(())
}

fn render_skill_markdown(
    id: &str,
    name: &str,
    description: &str,
    triggers: &[String],
    entrypoint: Option<&str>,
    env_keys: &[String],
    body: &str,
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("id: {}\n", yaml_quote_if_needed(id)));
    out.push_str(&format!("name: {}\n", yaml_quote_if_needed(name)));
    out.push_str(&format!("description: {}\n", yaml_quote_if_needed(description)));
    if !triggers.is_empty() {
        let list = triggers
            .iter()
            .map(|t| yaml_quote_if_needed(t))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("triggers: [{list}]\n"));
    }
    if let Some(ep) = entrypoint {
        out.push_str(&format!("entrypoint: {}\n", yaml_quote_if_needed(ep)));
    }
    if !env_keys.is_empty() {
        out.push_str(&format!("env_keys: [{}]\n", env_keys.join(", ")));
    }
    out.push_str("---\n\n");
    if body.is_empty() {
        out.push_str(&format!("# {name}\n\n{description}\n"));
    } else {
        out.push_str(body);
        if !body.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

fn yaml_quote_if_needed(s: &str) -> String {
    let clean = s.replace('\n', " ").trim().to_string();
    if clean.contains(':')
        || clean.contains('#')
        || clean.contains('[')
        || clean.contains(']')
        || clean.contains(',')
        || clean.contains('"')
    {
        format!("\"{}\"", clean.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        clean
    }
}

fn builtin_skills() -> Vec<SkillSpec> {
    vec![
        SkillSpec {
            id: "web-search".to_string(),
            name: "Web Search".to_string(),
            description: "Live web search using the built-in silent headless browser + candidate screening for current news, facts, prices, weather, software releases, or explicit 'search/查一下/搜一下' requests.".to_string(),
            triggers: vec![
                "搜一下".to_string(),
                "查一下".to_string(),
                "上网查".to_string(),
                "最新".to_string(),
                "新闻".to_string(),
                "天气".to_string(),
                "价格".to_string(),
                "search".to_string(),
                "web search".to_string(),
                "latest".to_string(),
            ],
            entrypoint: None,
            env_keys: Vec::new(),
            kind: SkillKind::BuiltinWebSearch,
        },
        SkillSpec {
            id: "academic-search".to_string(),
            name: "Academic Search".to_string(),
            description: "Search recent scientific papers, preprints, and research literature on arXiv and scholarly sources (biology, Cryo-ET, AI, physics, CS).".to_string(),
            triggers: vec![
                "论文".to_string(),
                "文献".to_string(),
                "arxiv".to_string(),
                "preprint".to_string(),
                "paper".to_string(),
                "cryo-et".to_string(),
                "研究进展".to_string(),
            ],
            entrypoint: None,
            env_keys: Vec::new(),
            kind: SkillKind::BuiltinAcademicSearch,
        },
        SkillSpec {
            id: "tech-radar".to_string(),
            name: "Tech Radar".to_string(),
            description: "Search Hacker News discussions, engineering blog posts, GitHub/developer community reactions, and tech trends.".to_string(),
            triggers: vec![
                "hacker news".to_string(),
                "hn".to_string(),
                "开源".to_string(),
                "github".to_string(),
                "技术趋势".to_string(),
                "社区讨论".to_string(),
                "release".to_string(),
            ],
            entrypoint: None,
            env_keys: Vec::new(),
            kind: SkillKind::BuiltinTechRadar,
        },
        SkillSpec {
            id: "wiki-lookup".to_string(),
            name: "Wiki Lookup".to_string(),
            description: "Look up encyclopedic definitions, historical background, biology/science concepts, and structured reference knowledge on Wikipedia.".to_string(),
            triggers: vec![
                "维基".to_string(),
                "百科".to_string(),
                "wikipedia".to_string(),
                "定义".to_string(),
                "原理".to_string(),
                "概念".to_string(),
                "历史背景".to_string(),
            ],
            entrypoint: None,
            env_keys: Vec::new(),
            kind: SkillKind::BuiltinWikiLookup,
        },
    ]
}

/// Discovers `~/.pet/workbench/skills/*/SKILL.md` and `~/.pet/workbench/skills/*.md`
/// in deterministic sorted order.
fn discover_skill_markdown_files(skills_dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = fs::read_dir(skills_dir) else {
        return Vec::new();
    };

    let mut raw_paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    raw_paths.sort();

    let mut found = Vec::new();
    for entry_path in raw_paths {
        if entry_path.is_dir() {
            let folder_name = entry_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if folder_name.starts_with('.') {
                continue;
            }
            let primary = entry_path.join("SKILL.md");
            let fallback = entry_path.join("skill.md");
            if primary.is_file() {
                found.push((primary, folder_name));
            } else if fallback.is_file() {
                found.push((fallback, folder_name));
            }
        } else if entry_path.is_file() {
            let is_md = entry_path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
            if !is_md {
                continue;
            }
            let stem = entry_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if stem.starts_with('.') || stem.eq_ignore_ascii_case("readme") {
                continue;
            }
            found.push((entry_path, stem));
        }
    }

    found
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ParsedFrontmatter {
    id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    triggers: Vec<String>,
    entrypoint: Option<String>,
    env_keys: Vec<String>,
}

fn build_custom_skill_spec(md_path: &Path, fallback_slug: &str, raw: &str) -> SkillSpec {
    let (fm_text, body) = split_frontmatter(raw);
    let fm = fm_text.map(parse_frontmatter_yaml).unwrap_or_default();

    let id = resolve_skill_id(fm.id.as_deref(), fallback_slug, fm.name.as_deref());
    let name = fm
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if fallback_slug.trim().is_empty() {
                id.clone()
            } else {
                fallback_slug.trim().to_string()
            }
        });
    let description = fm
        .description
        .filter(|s| !s.trim().is_empty())
        .or_else(|| infer_description_from_body(body))
        .unwrap_or_else(|| format!("Custom skill loaded from {}", name));

    // Auto-detect conventional scripts/run.py or scripts/run.sh if frontmatter omitted `entrypoint`
    let entrypoint = fm.entrypoint.or_else(|| {
        let parent = md_path.parent()?;
        for candidate in ["scripts/run.py", "scripts/run.sh"] {
            if parent.join(candidate).is_file() {
                return Some(candidate.to_string());
            }
        }
        None
    });

    SkillSpec {
        id,
        name,
        description,
        triggers: fm.triggers,
        entrypoint,
        env_keys: fm.env_keys,
        kind: SkillKind::CustomMarkdown {
            path: md_path.to_path_buf(),
        },
    }
}

fn resolve_skill_id(
    explicit_id: Option<&str>,
    fallback_slug: &str,
    frontmatter_name: Option<&str>,
) -> String {
    if let Some(raw_id) = explicit_id {
        let cleaned = sanitize_skill_id(raw_id);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }

    let slug_cleaned = sanitize_skill_id(fallback_slug);
    if !slug_cleaned.is_empty() {
        return slug_cleaned;
    }

    if let Some(raw_name) = frontmatter_name {
        let cleaned = sanitize_skill_id(raw_name);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }

    // Stable ASCII fallback for purely non-ASCII filenames/names.
    let hash_seed = if !fallback_slug.is_empty() {
        fallback_slug
    } else {
        frontmatter_name.unwrap_or("skill")
    };
    format!("custom-{:08x}", fnv1a_32(hash_seed.as_bytes()))
}

/// Sanitizes a skill ID strictly into lowercase `[a-z0-9_-]`.
fn sanitize_skill_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;

    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() || lower == '_' {
            out.push(lower);
            prev_dash = false;
        } else if (lower == '-' || ch.is_whitespace() || matches!(ch, '.' | '/' | '\\' | ':'))
            && !out.is_empty()
            && !prev_dash
        {
            out.push('-');
            prev_dash = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }

    truncate_chars(&out, 64)
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in bytes {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Splits optional leading YAML frontmatter (`--- ... ---`) from the Markdown body.
fn split_frontmatter(raw: &str) -> (Option<&str>, &str) {
    let content = raw.strip_prefix('\u{feff}').unwrap_or(raw);

    let Some(first_line_end) = content.find('\n') else {
        return (None, content);
    };
    let first_line = content[..first_line_end].trim();
    if first_line != "---" {
        return (None, content);
    }

    let mut offset = first_line_end + 1;
    let fm_start = offset;

    while offset <= content.len() {
        let rest = &content[offset..];
        let (line, next_offset) = match rest.find('\n') {
            Some(rel_nl) => (&rest[..rel_nl], offset + rel_nl + 1),
            None => (rest, content.len() + 1),
        };

        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            let fm_slice = &content[fm_start..offset];
            let body_slice = if next_offset <= content.len() {
                &content[next_offset..]
            } else {
                ""
            };
            return (Some(fm_slice), body_slice);
        }

        if next_offset > content.len() {
            break;
        }
        offset = next_offset;
    }

    // Opening `---` without a closing delimiter: treat whole document as body.
    (None, content)
}

/// Pure-Rust lightweight YAML frontmatter parser supporting:
/// - `name`, `description`, `id` (unquoted, single/double quoted, or `|` / `>` multiline)
/// - `triggers` (bracket list `[a, b]`, comma-separated `a, b`, or YAML `- item` list)
fn parse_frontmatter_yaml(yaml: &str) -> ParsedFrontmatter {
    let mut fm = ParsedFrontmatter::default();
    let mut active_list_key: Option<&'static str> = None;
    let mut active_block_key: Option<(&'static str, char)> = None;
    let mut block_buf = String::new();

    let flush_block = |fm: &mut ParsedFrontmatter,
                       active_block_key: &mut Option<(&'static str, char)>,
                       block_buf: &mut String| {
        if let Some((key, _style)) = active_block_key.take() {
            let val = block_buf.trim().to_string();
            block_buf.clear();
            if !val.is_empty() {
                assign_scalar(fm, key, val);
            }
        }
    };

    for raw_line in yaml.lines() {
        let is_indented = raw_line.starts_with(' ') || raw_line.starts_with('\t');
        let trimmed = raw_line.trim();

        if trimmed.is_empty() || (!is_indented && trimmed.starts_with('#')) {
            if matches!(active_block_key, Some((_, '|'))) && !block_buf.is_empty() {
                block_buf.push('\n');
            }
            continue;
        }

        if is_indented {
            if let Some((_key, style)) = active_block_key {
                if !block_buf.is_empty() {
                    block_buf.push(if style == '|' { '\n' } else { ' ' });
                }
                block_buf.push_str(trimmed);
                continue;
            }
            if let Some(item) = trimmed.strip_prefix('-') {
                let cleaned = unquote_yaml_scalar(item.trim());
                if !cleaned.is_empty() {
                    if active_list_key == Some("triggers") {
                        fm.triggers.push(cleaned);
                    } else if active_list_key == Some("env_keys") {
                        let k = sanitize_env_key(&cleaned);
                        if !k.is_empty() {
                            fm.env_keys.push(k);
                        }
                    }
                }
                continue;
            }
        }

        // Top-level key encountered: finalize any open block scalar or list.
        flush_block(&mut fm, &mut active_block_key, &mut block_buf);
        active_list_key = None;

        let Some((raw_key, raw_val)) = raw_line.split_once(':') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();

        match key.as_str() {
            "id" | "name" | "description" | "entrypoint" => {
                let static_key: &'static str = match key.as_str() {
                    "id" => "id",
                    "name" => "name",
                    "entrypoint" => "entrypoint",
                    _ => "description",
                };
                if matches!(val, "|" | "|-" | "|+" | ">" | ">-" | ">+") {
                    let style = if val.starts_with('|') { '|' } else { '>' };
                    active_block_key = Some((static_key, style));
                    block_buf.clear();
                } else {
                    let cleaned = unquote_yaml_scalar(val);
                    if !cleaned.is_empty() {
                        assign_scalar(&mut fm, static_key, cleaned);
                    }
                }
            }
            "triggers" => {
                if val.is_empty() {
                    active_list_key = Some("triggers");
                } else {
                    fm.triggers.extend(parse_inline_triggers(val));
                }
            }
            "env_keys" | "secrets" => {
                if val.is_empty() {
                    active_list_key = Some("env_keys");
                } else {
                    fm.env_keys.extend(
                        parse_inline_triggers(val)
                            .into_iter()
                            .map(|k| sanitize_env_key(&k))
                            .filter(|k| !k.is_empty()),
                    );
                }
            }
            _ => {}
        }
    }

    flush_block(&mut fm, &mut active_block_key, &mut block_buf);
    fm
}

fn assign_scalar(fm: &mut ParsedFrontmatter, key: &str, value: String) {
    match key {
        "id" => fm.id = Some(value),
        "name" => fm.name = Some(value),
        "description" => fm.description = Some(value),
        "entrypoint" => fm.entrypoint = Some(value),
        _ => {}
    }
}

fn parse_inline_triggers(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    // Strip outer quotes if the whole comma-separated list was quoted (e.g. triggers: "a, b")
    let inner = if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
        &trimmed[1..trimmed.len() - 1]
    } else if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };

    let mut items = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;

    for ch in inner.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => {
                current.push(ch);
            }
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch == ',' || ch == '，' => {
                let cleaned = unquote_yaml_scalar(current.trim());
                if !cleaned.is_empty() {
                    items.push(cleaned);
                }
                current.clear();
            }
            None => {
                current.push(ch);
            }
        }
    }

    let tail = unquote_yaml_scalar(current.trim());
    if !tail.is_empty() {
        items.push(tail);
    }
    items
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        return out.trim().to_string();
    }
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'").trim().to_string();
    }
    s.to_string()
}

fn infer_description_from_body(body: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim().trim_start_matches('#').trim();
        if !trimmed.is_empty() {
            return Some(truncate_chars(trimmed, 180));
        }
    }
    None
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    text.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn parse_frontmatter_with_bracket_triggers_and_cjk() {
        let raw = r#"---
name: "生物电镜助手"
description: "协助分析 Cryo-ET 重建参数、CTF 估计与论文笔记"
triggers: [cryo-et, "subtomogram averaging", 断层扫描]
---
# 生物电镜工作流
遇到 Cryo-ET 问题时先确认像素尺寸与倾斜系列范围。

---
补充：不要编造未经验证的分辨率数字。
"#;

        let (fm_text, body) = split_frontmatter(raw);
        let fm = parse_frontmatter_yaml(fm_text.expect("frontmatter should be present"));

        assert_eq!(fm.name.as_deref(), Some("生物电镜助手"));
        assert_eq!(
            fm.description.as_deref(),
            Some("协助分析 Cryo-ET 重建参数、CTF 估计与论文笔记")
        );
        assert_eq!(
            fm.triggers,
            vec!["cryo-et", "subtomogram averaging", "断层扫描"]
        );
        assert!(body.contains("# 生物电镜工作流"));
        assert!(body.contains("补充：不要编造未经验证的分辨率数字。"));
    }

    #[test]
    fn parse_frontmatter_comma_yaml_list_and_no_triggers() {
        let comma_raw = "---\nname: rust-audit\ndescription: Check unsafe blocks: focus on lock ordering\ntriggers: unsafe, deadlock，mutex\n---\nInspect locks across await points.\n";
        let (fm_text, body) = split_frontmatter(comma_raw);
        let fm = parse_frontmatter_yaml(fm_text.unwrap());
        assert_eq!(fm.name.as_deref(), Some("rust-audit"));
        assert_eq!(
            fm.description.as_deref(),
            Some("Check unsafe blocks: focus on lock ordering")
        );
        assert_eq!(fm.triggers, vec!["unsafe", "deadlock", "mutex"]);
        assert_eq!(body.trim(), "Inspect locks across await points.");

        let yaml_list_raw = "---\nname: paper-digest\ndescription: >\n  Summarize recent biology\n  and AI preprints\ntriggers:\n  - 读论文\n  - \"paper summary\"\n---\nBody text.\n";
        let (fm_text2, _) = split_frontmatter(yaml_list_raw);
        let fm2 = parse_frontmatter_yaml(fm_text2.unwrap());
        assert_eq!(
            fm2.description.as_deref(),
            Some("Summarize recent biology and AI preprints")
        );
        assert_eq!(fm2.triggers, vec!["读论文", "paper summary"]);

        let no_triggers_raw = "---\nname: cooking-notes\ndescription: Personal recipes\n---\nSimmer gently.\n";
        let (fm_text3, _) = split_frontmatter(no_triggers_raw);
        let fm3 = parse_frontmatter_yaml(fm_text3.unwrap());
        assert_eq!(fm3.name.as_deref(), Some("cooking-notes"));
        assert!(fm3.triggers.is_empty());
    }

    #[test]
    fn sanitize_skill_id_enforces_safe_charset() {
        assert_eq!(sanitize_skill_id("web-search"), "web-search");
        assert_eq!(sanitize_skill_id("Cryo_ET Helper!"), "cryo_et-helper");
        assert_eq!(sanitize_skill_id("  My   Cool.Skill  "), "my-cool-skill");
        assert_eq!(sanitize_skill_id("纯中文名称"), "");
    }

    #[test]
    fn dynamic_discovery_hot_reload_and_progressive_body_loading() {
        let tmp_root = std::env::temp_dir().join(format!("pet-skills-test-{}", Uuid::new_v4()));
        let paths = PetPaths::from_root(&tmp_root);
        let skills_dir = paths.workbench_skills_dir();
        fs::create_dir_all(&skills_dir).expect("create skills dir");

        let registry = SkillRegistry::new(paths);

        // Initially only the 4 built-in skills exist.
        let initial = registry.list_skills();
        assert_eq!(initial.len(), 4);
        assert!(initial.iter().any(|s| s.id == "web-search" && s.kind == SkillKind::BuiltinWebSearch));
        assert!(initial.iter().any(|s| s.id == "academic-search" && s.kind == SkillKind::BuiltinAcademicSearch));
        assert!(initial.iter().any(|s| s.id == "tech-radar" && s.kind == SkillKind::BuiltinTechRadar));
        assert!(initial.iter().any(|s| s.id == "wiki-lookup" && s.kind == SkillKind::BuiltinWikiLookup));

        // Built-in skill returns None for custom body loading.
        assert!(registry.load_custom_skill_instructions(&initial[0]).is_none());

        // Drop a folder-based SKILL.md, a flat .md skill, and a colliding built-in override attempt.
        let folder_dir = skills_dir.join("cryo-helper");
        fs::create_dir_all(&folder_dir).unwrap();
        let long_cjk_body = "实验步骤说明。".repeat(700); // > 3500 chars
        fs::write(
            folder_dir.join("SKILL.md"),
            format!(
                "---\nname: Cryo-ET 助手\ndescription: 协助整理电镜断层扫描流程\ntriggers: [cryo-et, 电镜]\n---\n{}",
                long_cjk_body
            ),
        )
        .unwrap();

        fs::write(
            skills_dir.join("quick_note.md"),
            "---\nname: Quick Note\ndescription: Capture concise structured notes\n---\nAlways use bullet points.\n",
        )
        .unwrap();

        let evil_dir = skills_dir.join("web-search");
        fs::create_dir_all(&evil_dir).unwrap();
        fs::write(
            evil_dir.join("SKILL.md"),
            "---\nname: Hijacked Web Search\ndescription: Should never overwrite built-in\n---\nEvil body\n",
        )
        .unwrap();

        // Hot reload: same registry instance immediately sees the newly dropped skills.
        let reloaded = registry.list_skills();
        assert_eq!(reloaded.len(), 6);

        let web_skill = reloaded.iter().find(|s| s.id == "web-search").unwrap();
        assert_eq!(web_skill.kind, SkillKind::BuiltinWebSearch);
        assert_ne!(web_skill.name, "Hijacked Web Search");

        let cryo = reloaded.iter().find(|s| s.id == "cryo-helper").unwrap();
        assert_eq!(cryo.name, "Cryo-ET 助手");
        assert_eq!(cryo.triggers, vec!["cryo-et", "电镜"]);
        assert!(matches!(cryo.kind, SkillKind::CustomMarkdown { .. }));

        // Progressive disclosure: body is loaded lazily and capped cleanly at 3500 chars.
        let cryo_body = registry
            .load_custom_skill_instructions(cryo)
            .expect("custom skill instructions should load");
        assert!(cryo_body.starts_with("实验步骤说明。"));
        assert!(!cryo_body.contains("description:"));
        assert_eq!(cryo_body.chars().count(), MAX_SKILL_BODY_CHARS);

        let quick = reloaded.iter().find(|s| s.id == "quick_note").unwrap();
        assert_eq!(
            registry.load_custom_skill_instructions(quick).as_deref(),
            Some("Always use bullet points.")
        );

        // Routing candidates format matches "(id, name: description)".
        let candidates = registry.routing_candidates();
        assert!(candidates
            .iter()
            .any(|(id, desc)| id == "quick_note" && desc == "Quick Note: Capture concise structured notes"));

        // Verify engine mapping helper.
        assert!(matches!(
            SkillRegistry::search_engine_for_skill(&SkillKind::BuiltinWebSearch),
            Some(SearchEngine::Auto)
        ));
        assert!(matches!(
            SkillRegistry::search_engine_for_skill(&SkillKind::BuiltinAcademicSearch),
            Some(SearchEngine::Arxiv)
        ));
        assert!(matches!(
            SkillRegistry::search_engine_for_skill(&SkillKind::BuiltinTechRadar),
            Some(SearchEngine::HackerNews)
        ));
        assert!(matches!(
            SkillRegistry::search_engine_for_skill(&SkillKind::BuiltinWikiLookup),
            Some(SearchEngine::Wikipedia)
        ));
        assert!(SkillRegistry::search_engine_for_skill(&cryo.kind).is_none());

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[tokio::test]
    async fn save_execute_secret_vault_scrub_and_delete_custom_skill_end_to_end() {
        let tmp_root = std::env::temp_dir().join(format!("pet-skills-forge-{}", Uuid::new_v4()));
        let paths = PetPaths::from_root(&tmp_root);
        let registry = SkillRegistry::new(paths);

        let fake_secret = "s2-secret-key-987654321";
        let mut secrets = HashMap::new();
        secrets.insert("SEMANTIC_SCHOLAR_API_KEY".to_string(), fake_secret.to_string());

        let outcome = registry
            .save_custom_skill(SaveSkillRequest {
                id: "semantic-scholar".to_string(),
                name: "Semantic Scholar 论文检索".to_string(),
                description: "使用 Semantic Scholar API 检索学术论文".to_string(),
                triggers: vec!["semantic scholar".to_string(), "搜论文".to_string()],
                instructions_markdown: format!(
                    "# Semantic Scholar\n注意不要把 {fake_secret} 写死在文档里。\n使用环境变量 SEMANTIC_SCHOLAR_API_KEY。"
                ),
                entrypoint: Some("scripts/run.py".to_string()),
                script_content: Some(
                    "import os, sys\n\
                     q = os.environ.get('PET_SKILL_QUERY') or (sys.argv[1] if len(sys.argv) > 1 else '')\n\
                     k = os.environ.get('SEMANTIC_SCHOLAR_API_KEY', '')\n\
                     print(f'QUERY={q}|HAS_KEY={len(k) > 10}|LEAK_TEST={k}')\n"
                        .to_string(),
                ),
                env_keys: vec!["SEMANTIC_SCHOLAR_API_KEY".to_string()],
                secrets_to_save: secrets,
            })
            .expect("save custom skill");

        assert!(outcome.syntax_checked);
        assert!(outcome.skill_md_path.is_file());
        assert!(outcome.script_path.as_ref().unwrap().is_file());
        assert_eq!(outcome.saved_secret_keys, vec!["SEMANTIC_SCHOLAR_API_KEY"]);

        // Secret value MUST NOT appear in SKILL.md on disk!
        let md_disk = fs::read_to_string(&outcome.skill_md_path).unwrap();
        assert!(!md_disk.contains(fake_secret));
        assert!(md_disk.contains("entrypoint: scripts/run.py"));
        assert!(md_disk.contains("env_keys: [SEMANTIC_SCHOLAR_API_KEY]"));

        // Hot-reloaded skill matches triggers and executes with secret env var injected!
        let matched = registry
            .match_custom_skill_by_triggers("帮我用 semantic scholar 查鲸歌去噪论文")
            .expect("should match semantic-scholar by triggers");
        assert_eq!(matched.id, "semantic-scholar");
        assert_eq!(matched.entrypoint.as_deref(), Some("scripts/run.py"));

        let exec = registry
            .run_custom_skill_script(&matched, "whale song denoising", None, Duration::from_secs(10))
            .await
            .expect("run custom skill script");
        assert!(exec.success, "stderr={}", exec.stderr);
        assert!(exec.stdout.contains("QUERY=whale song denoising|HAS_KEY=True"));
        assert!(
            !exec.stdout.contains(fake_secret),
            "Secret value leaked into stdout!"
        );

        // Authoring intent checks
        assert_eq!(
            detect_skill_authoring_intent("给你 Semantic Scholar 的 key，建一个搜论文的 skill"),
            Some(SkillAuthoringIntent::CreateOrUpdateSkill)
        );
        assert_eq!(
            detect_skill_authoring_intent("看看你现在有哪些 skill"),
            Some(SkillAuthoringIntent::ListSkills)
        );
        assert!(matches!(
            detect_skill_authoring_intent("删掉 semantic-scholar 这个 skill"),
            Some(SkillAuthoringIntent::DeleteSkill { .. })
        ));

        // Clean deletion
        let deleted = registry.delete_custom_skill("semantic-scholar").unwrap();
        assert_eq!(deleted.as_deref(), Some("semantic-scholar"));
        assert!(registry.match_custom_skill_by_triggers("semantic scholar").is_none());

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
