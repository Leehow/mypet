//! Claude/Antigravity-compatible Agent Skills registry with progressive disclosure
//! and TypeSafe Jev / LLM skill-routing support.
//!
//! Built-in native skills work out of the box with zero external setup, while custom
//! Markdown skills dropped under `~/.pet/workbench/skills/*/SKILL.md` or
//! `~/.pet/workbench/skills/*.md` are discovered dynamically on each call (hot reload).
//! Only lightweight YAML frontmatter metadata is loaded during listing/routing; the full
//! Markdown instruction body is read lazily only when a custom skill is actually matched.

use crate::jev::{JevClient, SkillSelectionResult};
use pet_limbs::SearchEngine;
use pet_spine::PetPaths;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Maximum character length loaded from a custom `SKILL.md` instruction body.
const MAX_SKILL_BODY_CHARS: usize = 3500;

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
    pub kind: SkillKind,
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

    SkillSpec {
        id,
        name,
        description,
        triggers: fm.triggers,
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
            if let Some(item) = trimmed
                .strip_prefix('-')
                .filter(|_| active_list_key == Some("triggers"))
            {
                let cleaned = unquote_yaml_scalar(item.trim());
                if !cleaned.is_empty() {
                    fm.triggers.push(cleaned);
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
            "id" | "name" | "description" => {
                let static_key: &'static str = match key.as_str() {
                    "id" => "id",
                    "name" => "name",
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
}
