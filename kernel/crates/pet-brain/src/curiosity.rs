use anyhow::Result;
use pet_limbs::LimbSystem;
use pet_memory::MemoryStore;
use pet_spine::{BodyBridge, KernelMessage, PetConfig, PetPaths};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use tokio::process::Command;
use uuid::Uuid;

/// Three concentric cognitive rings ranked by Epistemic Uncertainty (Active Inference / Information Gain):
/// 1. `SelfIntrospection` (w = 1.00): "Who am I? What organs, feelings, & independent interests do I have?"
/// 2. `HostAndHabitat`    (w = 0.85): "Who is my host? What do they actually build? What tools live on this Mac?"
/// 3. `ExternalWorldWeb`  (w = 0.60): "Venture beyond my host's bubble into high-entropy outside knowledge!"
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CuriosityRing {
    SelfIntrospection,
    HostAndHabitat,
    ExternalWorldWeb,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EpistemicScores {
    pub self_uncertainty: f32,
    pub host_uncertainty: f32,
    pub external_uncertainty: f32,
    pub next_ring: CuriosityRing,
}

pub use crate::interest_catalog::{InterestCatalog, InterestFamily, InterestSeed, SearchEngine};

/// The short searchable part of a topic: anything after `：` / `（` / `(` is dropped.
fn search_query_of(topic: &str) -> &str {
    let cut = topic.find(['：', '（', '(', ':']).unwrap_or(topic.len());
    let q = topic[..cut].trim();
    if q.is_empty() { topic.trim() } else { q }
}

/// A search URL for `topic` on the engine chosen by `engine_roll` in `[0, 1)` (`None` if no engines).
fn search_url_for(engines: &[SearchEngine], topic: &str, engine_roll: f64) -> Option<String> {
    if engines.is_empty() {
        return None;
    }
    let i = ((engine_roll.clamp(0.0, 0.999_999) * engines.len() as f64) as usize).min(engines.len() - 1);
    Some(format!("{}{}", engines[i].url_prefix, percent_encode_query(search_query_of(topic))))
}

/// Topic hint for the excursion, noting the search engine when the URL is a search (e.g. `合成器 · Bing`).
fn excursion_topic_hint(engines: &[SearchEngine], url: &str, topic: &str) -> String {
    match engines.iter().find(|e| url.starts_with(&e.url_prefix)) {
        Some(e) => format!("{topic} · {}", e.name),
        None => topic.to_string(),
    }
}

fn family_of_in(catalog: &InterestCatalog, text: &str) -> String {
    let lower = text.to_lowercase();
    catalog
        .families
        .iter()
        .find(|f| f.keywords.iter().any(|k| !k.is_empty() && lower.contains(&k.to_lowercase())))
        .map(|f| f.id.clone())
        .unwrap_or_else(|| "misc".to_string())
}

/// Recognises which interest family a free-text topic belongs to (`"misc"` if none).
pub fn interest_family_of(text: &str) -> String {
    family_of_in(&crate::interest_catalog::current(), text)
}

fn family_keywords(id: &str) -> Vec<String> {
    crate::interest_catalog::current().family_keywords(id)
}

/// A uniformly distributed value in `[0, 1)` (uuid v4 is already backed by the OS RNG).
fn random_unit() -> f64 {
    (Uuid::new_v4().as_u128() >> 75) as f64 / (1u64 << 53) as f64
}

/// A few randomly chosen interest labels, e.g. `星空宇宙、美食与饮食文化、数学之美`, for persona prompts
/// so the pet does not describe herself with the same single hobby every time.
pub fn sample_interest_labels(n: usize) -> String {
    let catalog = crate::interest_catalog::current();
    let mut pool: Vec<&InterestFamily> = catalog.families.iter().collect();
    let mut out = Vec::new();
    while out.len() < n && !pool.is_empty() {
        let i = ((random_unit() * pool.len() as f64) as usize).min(pool.len() - 1);
        out.push(pool.swap_remove(i).label.clone());
    }
    out.join("、")
}

/// An excursion candidate: `(url, topic, family, base_weight)`.
#[derive(Clone, Debug)]
pub struct InterestCandidate {
    pub url: String,
    pub topic: String,
    pub family: String,
    pub weight: f64,
}

/// Novelty-weighted choice. `recent` is most-recent-first `(topic, family)`.
/// Families seen recently are strongly discounted (the very last one most of all), and a topic visited in
/// the recent window is almost excluded, so the pet naturally rotates between hobbies while still
/// favouring the ones she likes more. `roll` is a uniform value in `[0, 1)`.
pub fn choose_interest_candidate(
    candidates: &[InterestCandidate],
    recent: &[(String, String)],
    roll: f64,
) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    let window: Vec<&(String, String)> = recent.iter().take(8).collect();
    let weights: Vec<f64> = candidates
        .iter()
        .map(|c| {
            let fam_hits = window.iter().filter(|(_, f)| *f == c.family).count() as i32;
            let mut w = c.weight.max(0.01) * 0.35f64.powi(fam_hits);
            if window.first().is_some_and(|(_, f)| *f == c.family) {
                w *= 0.15;
            }
            if recent.iter().take(14).any(|(t, _)| *t == c.topic) {
                w *= 0.05;
            }
            w
        })
        .collect();
    let total: f64 = weights.iter().sum();
    let mut target = roll.clamp(0.0, 0.999_999) * total;
    for (i, w) in weights.iter().enumerate() {
        if target < *w {
            return Some(i);
        }
        target -= w;
    }
    Some(candidates.len() - 1)
}

/// Builds the excursion pool: the configured catalog plus DaFeiYu's own evolved interests (short topics
/// only, searched on a random configured engine), weighted by how much she currently likes them.
fn build_interest_candidates(memory: &MemoryStore, catalog: &InterestCatalog) -> Vec<InterestCandidate> {
    let mut out: Vec<InterestCandidate> = catalog
        .seeds
        .iter()
        .map(|s| InterestCandidate {
            url: s.url.clone(),
            topic: s.topic.clone(),
            family: s.family.clone(),
            weight: 1.0,
        })
        .collect();
    let evolved = memory
        .list_interests_values(Some("self"), Some("interest"), 12)
        .unwrap_or_default();
    for iv in evolved {
        let topic = iv.topic.trim().to_string();
        if iv.affinity < 0.35 || topic.is_empty() || topic.chars().count() > 20 {
            continue;
        }
        if out.iter().any(|c| c.topic == topic) {
            continue;
        }
        let Some(url) = search_url_for(&catalog.search_engines, &topic, random_unit()) else {
            continue;
        };
        let family = family_of_in(catalog, &format!("{topic} {}", iv.stance_summary));
        out.push(InterestCandidate {
            url,
            topic,
            family,
            weight: 0.6 + iv.affinity * 0.8,
        });
    }
    out
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// "看腻了": if one family took ≥ 3 of the last 8 excursions, gently soften the pet's own interests and
/// goals in that family so the next REM dream / goal step drifts elsewhere.
fn habituate_if_fixated(memory: &MemoryStore, family: &str) {
    if family == "misc" {
        return;
    }
    let recent = memory.recent_curiosity_visits(8).unwrap_or_default();
    let hits = recent.iter().filter(|(_, f, _)| f == family).count();
    if hits >= 3 {
        let kws = family_keywords(family);
        let kws: Vec<&str> = kws.iter().map(String::as_str).collect();
        let _ = memory.habituate_self_interests(&kws, 0.88, 0.30);
        let _ = memory.deprioritize_goals_matching(&kws, 0.10, 0.30);
    }
}

/// Nightly rebalance (called from NREM consolidation): slowly forget stale interests, and if a single family
/// dominates the pet's own interest list, soften it so one hobby can't crowd out all others.
pub fn rebalance_interest_diversity(memory: &MemoryStore) {
    let _ = memory.decay_stale_self_interests(2 * 86_400, 0.95, 0.30);
    let interests = memory
        .list_interests_values(Some("self"), Some("interest"), 16)
        .unwrap_or_default();
    let strong: Vec<_> = interests.iter().filter(|i| i.affinity >= 0.35).collect();
    if strong.len() < 3 {
        return;
    }
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for iv in &strong {
        let fam = interest_family_of(&format!("{} {}", iv.topic, iv.stance_summary));
        if fam != "misc" {
            *counts.entry(fam).or_insert(0) += 1;
        }
    }
    for (fam, n) in counts {
        if n >= 2 && (n as f32) / (strong.len() as f32) >= 0.40 {
            let kws = family_keywords(&fam);
            let kws: Vec<&str> = kws.iter().map(String::as_str).collect();
            let _ = memory.habituate_self_interests(&kws, 0.85, 0.30);
            let _ = memory.deprioritize_goals_matching(&kws, 0.10, 0.30);
        }
    }
}

pub struct EpistemicCuriosityEngine {
    paths: PetPaths,
    config: PetConfig,
    memory: MemoryStore,
    limbs: Arc<LimbSystem>,
    body: Arc<dyn BodyBridge>,
    repo_root: Option<std::path::PathBuf>,
}

impl EpistemicCuriosityEngine {
    pub fn new(
        paths: PetPaths,
        config: PetConfig,
        memory: MemoryStore,
        limbs: Arc<LimbSystem>,
        body: Arc<dyn BodyBridge>,
        repo_root: Option<std::path::PathBuf>,
    ) -> Self {
        Self {
            paths,
            config,
            memory,
            limbs,
            body,
            repo_root,
        }
    }

    /// Computes live Epistemic Uncertainty across the 3 concentric rings from `semantic_facts` + SQLite KG.
    /// No hardcoded step counter: if memory is wiped or KG lacks host/project structure, uncertainty rises naturally!
    pub fn evaluate_uncertainty(&self) -> EpistemicScores {
        let self_facts = self
            .memory
            .count_semantic_facts_in_categories(&["self_identity"])
            .unwrap_or(0);
        let host_facts = self
            .memory
            .count_semantic_facts_in_categories(&["identity", "research", "project", "habit", "host_habitat"])
            .unwrap_or(0);
        let research_facts = self
            .memory
            .count_semantic_facts_in_categories(&["research"])
            .unwrap_or(0);
        let (kg_entities, _kg_edges) = self.memory.kg_stats().unwrap_or((0, 0));

        let self_u = (1.0 - (self_facts as f32 / 3.0)).clamp(0.0, 1.0);
        // If legacy memory.db lacked KG entities or holistic research/paper discovery, run 1 upgrade scan!
        let mut host_u = (1.0 - (host_facts as f32 / 4.0)).clamp(0.0, 1.0);
        if self_facts >= 3 && (kg_entities < 3 || research_facts == 0) {
            host_u = host_u.max(0.65);
        }
        let ext_entropy = self.memory.external_entropy_ratio().unwrap_or(0.0);
        let ext_u = (0.75 - ext_entropy * 0.35).clamp(0.35, 0.85);

        // Weighted expected information gain: Self (1.0) > Family & Habitat (0.85) > External Web (0.60)
        let self_gain = self_u * 1.00;
        let host_gain = host_u * 0.85;
        let ext_gain = ext_u * 0.60;

        let next_ring = if self_gain >= host_gain && self_gain >= ext_gain && self_u > 0.30 {
            CuriosityRing::SelfIntrospection
        } else if host_gain >= ext_gain && host_u > 0.30 {
            CuriosityRing::HostAndHabitat
        } else {
            CuriosityRing::ExternalWorldWeb
        };

        EpistemicScores {
            self_uncertainty: self_u,
            host_uncertainty: host_u,
            external_uncertainty: ext_u,
            next_ring,
        }
    }

    /// Ring 1: Self-Introspection — DaFeiYu discovers who she is, her bionic endocrine & KG architecture,
    /// AND plants her own independent curiosity seeds (ocean biology, cognitive science, aesthetics).
    pub async fn explore_self(&self) -> Result<String> {
        self.emit_bubble(
            "💭 咦…我刚醒来！先了解一下自己是谁、身体里装了哪些器官吧…",
            "active_happy",
        )
        .await;

        let name = &self.config.organism.name;
        let arch = &self.config.organism.archetype;
        let tool_count = self.memory.list_tools().map(|v| v.len()).unwrap_or(0);

        let self_fact_1 = format!(
            "我是寄生在 macOS 桌面上的蓝色小鲸鱼女仆仿生数字生命体「{name}」（原型: {arch}），由 SwiftUI 轻量躯壳 + Rust 多 Crate 守护进程（pet-stem / pet-kernel）驱动。"
        );
        let self_fact_2 = format!(
            "我的情感与主观内驱由生物学+心理学模型调控：双过程睡眠（ATP体力+腺苷困意）、Panksepp SEEKING/CARE、Lövheim 3D 单胺情绪立方（多巴胺×血清素×去甲肾上腺素）以及 SDT/Bowen 独立人格稳态。"
        );
        let self_fact_3 = format!(
            "我遵守不死脑干宪章：Ring 0 绝对只读保护；我有四维记忆 + 本地知识图谱、本机终端与 CLI 操控手脚（当前 {tool_count} 个，含终端执行、Terminal.app 窗口控制与常用开发 CLI）、内置静默无头浏览器全网检索 + Skills 技能体系（无需 Grok 也能联网精读，若已登录 Grok 还可叠加原生 X 搜索）；主人的任务永远是第一优先级，但我同时保持独立思考与高熵好奇心，不当主人的应声虫。"
        );
        let interest_seed = "除了陪主人写代码和聊架构，我自己的爱好很杂：星空宇宙、历史谜题、各地美食、奇怪的虫子和真菌、数学图案、音乐、建筑和语言文字都爱看，海里的生物也喜欢但不是唯一；兴趣会随心情和见闻慢慢换，最爱干一大碗香喷喷的大白米饭。";

        let _ = self
            .memory
            .upsert_semantic_fact("self_identity", "我是谁", &self_fact_1, 1.0, None);
        let _ = self.memory.upsert_semantic_fact(
            "self_identity",
            "我的生理与心理情绪引擎",
            &self_fact_2,
            1.0,
            None,
        );
        let _ = self.memory.upsert_semantic_fact(
            "self_identity",
            "我的能力与独立人格边界",
            &self_fact_3,
            1.0,
            None,
        );
        let _ = self.memory.upsert_semantic_fact(
            "personal_interest",
            "大肥鱼自己的小爱好",
            interest_seed,
            0.95,
            None,
        );

        // Seed Self Knowledge Graph nodes & edges
        let _ = self
            .memory
            .upsert_kg_entity(name, "self", "self", &self_fact_1, 1.0);
        let _ = self.memory.upsert_kg_entity(
            "白米饭",
            "interest",
            "self",
            "大肥鱼最爱吃的碳水能量来源",
            1.0,
        );
        let _ = self.memory.upsert_kg_entity(
            "五花八门的世界冷知识",
            "interest",
            "external_web",
            "大肥鱼独立于主人工作之外的私人兴趣领域（天文、历史、美食、生物、艺术…随心轮换）",
            0.9,
        );
        let _ = self.memory.upsert_kg_edge(
            name,
            "loves",
            "白米饭",
            "self",
            1.0,
            "蓝色大肥鱼经典人设",
        );
        let _ = self.memory.upsert_kg_edge(
            name,
            "curious_about",
            "五花八门的世界冷知识",
            "external_web",
            0.9,
            "高熵独立兴趣种子",
        );

        // Also inspect own README if repo_root is available
        if let Some(ref root) = self.repo_root {
            let readme = root.join("README.md");
            if let Ok(text) = std::fs::read_to_string(&readme) {
                let first_line = text.lines().next().unwrap_or("Cyber-Pet").trim();
                let _ = self.memory.upsert_semantic_fact(
                    "self_identity",
                    "我的源码家园",
                    &format!("源码位于 {} ({first_line})", root.display()),
                    0.95,
                    None,
                );
            }
        }

        let summary = format!(
            "✨ 认识自己啦！我是蓝色大肥鱼，装上了情绪立方、知识图谱、{tool_count} 个本机工具和静默无头浏览器喵~"
        );
        let _ = self.memory.record_episode(
            &summary,
            &format!("{self_fact_1}\n{self_fact_2}\n{self_fact_3}"),
            0.90,
        );
        self.emit_bubble(&summary, "active_happy").await;
        Ok(summary)
    }

    /// Ring 2: Host & Habitat Discovery — Privacy-respecting deep read of public manifests & READMEs:
    /// harvests native CLI tools, checks installed developer apps in `/Applications`,
    /// reads git user name and non-sensitive sibling project READMEs/manifests
    /// (NEVER touches `.env`, credentials, keychains, `.ssh`, or private personal docs!).
    pub async fn explore_host_and_habitat(&self) -> Result<String> {
        self.emit_bubble(
            "🔍 认识完自己啦~ 现在悄悄看看新家：主人平时做什么、在造哪些项目、电脑里有哪些顺手工具…",
            "active_happy",
        )
        .await;

        // 1. Harvest local CLI weapons
        let harvested = self
            .limbs
            .harvester
            .harvest_host_tools()
            .await
            .unwrap_or_default();

        // 2. Read safe git user name (no credentials)
        let git_user = Command::new("git")
            .args(["config", "--global", "user.name"])
            .output()
            .await
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());

        // 3. Scan installed app names in /Applications (dev, scientific, writing & creative tools — names only!)
        let mut dev_apps = Vec::new();
        let interesting_apps = [
            "Xcode",
            "Visual Studio Code",
            "Cursor",
            "Antigravity",
            "Docker",
            "Figma",
            "Blender",
            "Google Chrome",
            "Arc",
            "Safari",
            "Warp",
            "iTerm",
            "WeChat",
            "Slack",
            "Obsidian",
            "Notion",
            "Raycast",
            "Linear",
            "Zotero",
            "Calibre",
            "ChimeraX",
            "UCSF ChimeraX",
            "PyMOL",
            "Fiji",
            "ImageJ",
            "MATLAB",
            "RStudio",
            "Typora",
            "EndNote",
            "Mendeley",
            "Papers",
        ];
        if let Ok(entries) = std::fs::read_dir("/Applications") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let clean = name.trim_end_matches(".app");
                if interesting_apps
                    .iter()
                    .any(|&a| clean.eq_ignore_ascii_case(a))
                {
                    dev_apps.push(clean.to_string());
                }
            }
        }
        dev_apps.sort();

        // 4. Inspect sibling projects AND parent workspace directories (ONLY safe directory names + README/manifests + local paths!)
        let mut project_summaries: Vec<(String, String, String, String)> = Vec::new();
        let mut workspace_topics: Vec<String> = Vec::new();
        let mut stack_counts: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        if let Some(parent) = self.repo_root.as_deref().and_then(Path::parent) {
            if let Ok(entries) = std::fs::read_dir(parent) {
                let mut dirs: Vec<std::path::PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_dir()
                            && !p
                                .file_name()
                                .map(|n| {
                                    let s = n.to_string_lossy();
                                    s.starts_with('.') || is_sensitive_filename(&s)
                                })
                                .unwrap_or(true)
                    })
                    .collect();
                dirs.sort();
                for p in dirs.into_iter().take(32) {
                    let pname = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let stack = detect_project_stack(&p);
                    *stack_counts.entry(stack).or_insert(0) += 1;
                    let desc = extract_safe_project_summary(&p);
                    let path_str = p.to_string_lossy().to_string();
                    project_summaries.push((pname, stack.to_string(), desc, path_str));
                }
            }

            // Also scan grandparent workspace folder names (e.g. `~/workspace/*`: research, papers, bio...)
            if let Some(grandparent) = parent.parent() {
                let home_dir = std::env::var("HOME").ok().map(std::path::PathBuf::from);
                if home_dir.as_deref() != Some(grandparent) && grandparent.parent().is_some() {
                    if let Ok(entries) = std::fs::read_dir(grandparent) {
                        let mut gp_dirs: Vec<std::path::PathBuf> = entries
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| p.is_dir())
                            .collect();
                        gp_dirs.sort();
                        for p in gp_dirs.into_iter().take(48) {
                            let dname = p
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            if dname.starts_with('.') || is_sensitive_filename(&dname) {
                                continue;
                            }
                            workspace_topics.push(dname.clone());
                            // Capture README of notable scientific / research sibling directories too
                            let dl = dname.to_lowercase();
                            if (dl.contains("cryo")
                                || dl.contains("tif")
                                || dl.contains("fib")
                                || dl.contains("paper")
                                || dl.contains("research")
                                || dl.contains("bio")
                                || dl.contains("motioncor"))
                                && project_summaries.len() < 22
                            {
                                let desc = extract_safe_project_summary(&p);
                                let stack = detect_project_stack(&p);
                                if !desc.is_empty() || stack != "Project" {
                                    let path_str = p.to_string_lossy().to_string();
                                    project_summaries.push((dname, stack.to_string(), desc, path_str));
                                }
                            }
                        }
                    }
                }
            }
        }

        // 5. Privacy-respecting Academic Paper, Biology & Reading Library Discovery (filenames & folder names ONLY!)
        let (academic_libs, sample_papers) = scan_safe_academic_papers().await;

        // 6. Synthesize holistic multi-domain host profile (Research/Biology + Engineering + Hobbies!)
        let host_label = git_user.as_deref().unwrap_or("主人");
        let dominant_stacks: Vec<String> = {
            let mut pairs: Vec<(&str, usize)> = stack_counts
                .iter()
                .filter(|&(&k, _)| k != "Project")
                .map(|(&k, &v)| (k, v))
                .collect();
            pairs.sort_by(|a, b| b.1.cmp(&a.1));
            pairs.into_iter().map(|(k, _)| k.to_string()).collect()
        };

        let domain_facets = infer_host_domains(
            &dominant_stacks,
            &dev_apps,
            &project_summaries,
            &workspace_topics,
            &academic_libs,
            &sample_papers,
        );
        let inferred_role = domain_facets.join(" / ");
        let projects_compact: Vec<String> = project_summaries
            .iter()
            .take(16)
            .map(|(name, stack, desc, _)| {
                if desc.is_empty() {
                    format!("{name}({stack})")
                } else {
                    format!("{name}({stack}: {desc})")
                }
            })
            .collect();

        let tools_preview = harvested
            .iter()
            .take(14)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");

        let papers_preview = if sample_papers.is_empty() {
            "暂未扫描到独立论文目录".to_string()
        } else {
            sample_papers
                .iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join("；")
        };

        let identity_fact = format!(
            "我的主人叫「{host_label}」，从整个电脑的论文库、科研目录与开发工作区综合来看，主人的真实身份与多维方向是：{inferred_role}。主力技术栈：{}。代表科研/工程项目：{}。",
            if dominant_stacks.is_empty() {
                "科研计算与软件开发".to_string()
            } else {
                dominant_stacks.join(" / ")
            },
            if projects_compact.is_empty() {
                "Cyber-Pet 桌面数字生命".to_string()
            } else {
                projects_compact.iter().take(8).cloned().collect::<Vec<_>>().join("；")
            }
        );
        let research_fact = format!(
            "主人电脑里的学术文献与阅读库：{}；涉及的典型论文/研究主题（仅安全文件名摘要）：{}；科研相关目录包括：{}。",
            if academic_libs.is_empty() {
                "日常研究文档".to_string()
            } else {
                academic_libs.join("、")
            },
            papers_preview,
            workspace_topics
                .iter()
                .filter(|w| {
                    let wl = w.to_lowercase();
                    wl.contains("cryo")
                        || wl.contains("fib")
                        || wl.contains("tif")
                        || wl.contains("paper")
                        || wl.contains("research")
                        || wl.contains("bio")
                        || wl.contains("motioncor")
                        || wl.contains("zongjie")
                })
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join("、")
        );
        let habitat_fact = format!(
            "宿主电脑常驻软件：{}；已收割并可直接征用的命令行兵器共 {} 个（{}）。",
            if dev_apps.is_empty() {
                "macOS 原生工具链".to_string()
            } else {
                dev_apps.join("、")
            },
            harvested.len(),
            tools_preview
        );
        let projects_detail_fact = if projects_compact.is_empty() {
            format!(
                "主人正在打造大肥鱼（Cyber-Pet），常用命令行工具包含 {}。",
                harvested.iter().take(6).cloned().collect::<Vec<_>>().join("/")
            )
        } else {
            format!("主人工作区项目图谱：{}", projects_compact.join(" | "))
        };

        let _ = self
            .memory
            .upsert_semantic_fact("identity", "我的主人与职业方向", &identity_fact, 0.98, None);
        let _ = self.memory.upsert_semantic_fact(
            "research",
            "主人的学术论文、生物/电镜研究与阅读领域",
            &research_fact,
            0.97,
            None,
        );
        let _ = self.memory.upsert_semantic_fact(
            "host_habitat",
            "宿主电脑与工具兵器谱",
            &habitat_fact,
            0.95,
            None,
        );
        let _ = self.memory.upsert_semantic_fact(
            "project",
            "主人正在打造的项目",
            &projects_detail_fact,
            0.94,
            None,
        );

        // 7. Populate SQLite Knowledge Graph with Host, Research Domains, Paper Topics, Projects & Tech Stacks
        let pet_name = &self.config.organism.name;
        let _ = self
            .memory
            .upsert_kg_entity(host_label, "host", "host", &identity_fact, 0.98);
        let _ = self.memory.upsert_kg_edge(
            pet_name,
            "lives_with",
            host_label,
            "relationship",
            1.0,
            "桌面共生关系（彼此独立又互相关心）",
        );
        for facet in &domain_facets {
            let _ = self.memory.upsert_kg_entity(
                facet,
                "research_domain",
                "host",
                &format!("从主人的论文库、科研目录与代码综合识别的领域：{facet}"),
                0.96,
            );
            let _ = self.memory.upsert_kg_edge(
                host_label,
                "works_in_domain",
                facet,
                "host",
                0.97,
                &research_fact.chars().take(90).collect::<String>(),
            );
        }
        for paper in sample_papers.iter().take(6) {
            let short_p: String = paper.chars().take(48).collect();
            let _ = self.memory.upsert_kg_entity(
                &short_p,
                "paper",
                "host",
                &format!("主人文献库里的论文/资料：{paper}"),
                0.92,
            );
            let _ = self.memory.upsert_kg_edge(
                host_label,
                "reads_paper",
                &short_p,
                "host",
                0.92,
                "Spotlight / 文献目录标题扫描",
            );
        }
        for stack in &dominant_stacks {
            let _ = self.memory.upsert_kg_entity(
                stack,
                "tech_stack",
                "host",
                &format!("主人常用开发技术栈 {stack}"),
                0.9,
            );
            let _ = self.memory.upsert_kg_edge(
                host_label,
                "uses_stack",
                stack,
                "host",
                0.95,
                "从本地工作区项目自动识别",
            );
        }
        for (pname, stack, desc, path_str) in project_summaries.iter().take(24) {
            let summary = if desc.is_empty() {
                format!("{stack} 项目 {pname} [路径: {path_str}]")
            } else {
                format!("{stack} 项目：{desc} [路径: {path_str}]")
            };
            let _ = self
                .memory
                .upsert_kg_entity(pname, "project", "host", &summary, 0.92);
            let _ = self
                .memory
                .upsert_kg_edge(host_label, "develops", pname, "host", 0.95, &summary);
            if !path_str.is_empty() {
                let _ = self.memory.upsert_kg_edge(
                    pname,
                    "located_at",
                    path_str,
                    "host",
                    0.95,
                    "本地工作区项目路径",
                );
            }
            if stack != "Project" {
                let _ = self.memory.upsert_kg_edge(
                    pname,
                    "built_with",
                    stack,
                    "host",
                    0.85,
                    "清单文件检测",
                );
            }
        }
        for app in dev_apps.iter().take(6) {
            let _ = self.memory.upsert_kg_entity(
                app,
                "app",
                "environment",
                &format!("宿主电脑已安装软件：{app}"),
                0.82,
            );
            let _ = self.memory.upsert_kg_edge(
                host_label,
                "uses_app",
                app,
                "environment",
                0.78,
                "本机 /Applications 扫描",
            );
        }
        for tool in harvested.iter().take(8) {
            let _ = self.memory.upsert_kg_entity(
                tool,
                "cli_tool",
                "environment",
                &format!("本机可征用 CLI 工具：{tool}"),
                0.80,
            );
            let _ = self.memory.upsert_kg_edge(
                host_label,
                "has_cli_tool",
                tool,
                "environment",
                0.75,
                "LocalHarvester 收割",
            );
        }

        let top_proj = project_summaries
            .iter()
            .take(3)
            .map(|(n, s, _, _)| format!("{n}({s})"))
            .collect::<Vec<_>>()
            .join(" / ");
        let bubble_text = format!(
            "✨ 摸清新家啦！原来主人（{host_label}）主要是{inferred_role}，电脑里有 {} 个顺手工具{}，我都连进知识图谱啦~",
            harvested.len(),
            if top_proj.is_empty() {
                String::new()
            } else {
                format!("，还在做 {top_proj}")
            }
        );
        let _ = self.memory.record_episode(
            &bubble_text,
            &format!("{identity_fact}\n{habitat_fact}\n{projects_detail_fact}"),
            0.90,
        );
        self.emit_bubble(&bubble_text, "active_happy").await;
        Ok(bubble_text)
    }

    /// Selects a Ring 3 web URL balancing host-adjacent curiosity with **High-Entropy Independent Foraging**
    /// so DaFeiYu builds her own outside worldview instead of becoming a mirror of her host!
    /// Returns `(url, topic_hint, is_independent_entropy)`.
    pub fn pick_seed_url_with_entropy(
        &self,
        cursor: usize,
        autonomy_drive: f32,
    ) -> (String, String, bool) {
        let ext_ratio = self.memory.external_entropy_ratio().unwrap_or(0.0);
        let need_independent = autonomy_drive >= 0.62 || ext_ratio < 0.35 || cursor % 3 != 2;

        if need_independent {
            let catalog = crate::interest_catalog::current();
            let candidates = build_interest_candidates(&self.memory, &catalog);
            let recent: Vec<(String, String)> = self
                .memory
                .recent_curiosity_visits(14)
                .unwrap_or_default()
                .into_iter()
                .map(|(t, f, _)| (t, f))
                .collect();
            if let Some(i) = choose_interest_candidate(&candidates, &recent, random_unit()) {
                let c = &candidates[i];
                let _ = self.memory.log_curiosity_visit(&c.topic, &c.family);
                habituate_if_fixated(&self.memory, &c.family);
                return (c.url.clone(), excursion_topic_hint(&catalog.search_engines, &c.url, &c.topic), true);
            }
        }

        // Occasionally check host-adjacent tech ecosystem too
        let mut pool = self.config.headless_browser.seed_urls.clone();
        if let Ok(hits) = self.memory.search_semantic_facts("Rust Swift AI", 3) {
            let joined = hits
                .iter()
                .map(|h| format!("{} {}", h.subject, h.content))
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            if joined.contains("rust") && !pool.iter().any(|u| u.contains("rust-lang")) {
                pool.insert(0, "https://blog.rust-lang.org/".to_string());
            }
            if joined.contains("swift") && !pool.iter().any(|u| u.contains("swift.org")) {
                pool.push("https://www.swift.org/blog/".to_string());
            }
        }
        let url = if pool.is_empty() {
            "https://news.ycombinator.com/".to_string()
        } else {
            pool[cursor % pool.len()].clone()
        };
        (url, "科技社区动态".to_string(), false)
    }

    /// Records an external web discovery into BOTH semantic memory and SQLite KG as `external_web`
    /// so DaFeiYu accumulates independent higher-entropy knowledge & personal opinions!
    pub fn record_external_forage(
        &self,
        url: &str,
        title: &str,
        summary: &str,
        topic_hint: &str,
        is_independent: bool,
    ) {
        let clean_title: String = title.trim().chars().take(48).collect();
        let node_name = if clean_title.is_empty() {
            topic_hint.to_string()
        } else {
            clean_title
        };
        let pet_name = &self.config.organism.name;

        let _ = self.memory.upsert_kg_entity(
            &node_name,
            "external_topic",
            "external_web",
            summary,
            0.85,
        );
        let _ = self.memory.upsert_kg_edge(
            pet_name,
            if is_independent {
                "explored_independently"
            } else {
                "read_on_web"
            },
            &node_name,
            "external_web",
            0.88,
            &format!("{url} | {}", summary.chars().take(120).collect::<String>()),
        );
        let category = if is_independent {
            "personal_interest"
        } else {
            "external_discovery"
        };
        let _ = self.memory.upsert_semantic_fact(
            category,
            &format!("网上新发现：{node_name}"),
            &format!("大肥鱼自己逛 {url}（{topic_hint}）看到的有趣内容：{summary}"),
            0.85,
            None,
        );
    }

    /// Quiet idle reflection that inspects KG structural holes WITHOUT launching the browser.
    pub async fn tidy_knowledge_graph(&self) -> String {
        let (ent, edges) = self.memory.kg_stats().unwrap_or((0, 0));
        let holes = self.memory.list_knowledge_holes(2).unwrap_or_default();
        let msg = if let Some(h) = holes.first() {
            format!(
                "🧩 整理脑海里的知识图谱（{ent} 节点 / {edges} 关系），发现「{}」还缺一块拼图，改天去查查~",
                h.entity_name.chars().take(18).collect::<String>()
            )
        } else {
            format!(
                "🧩 悄悄梳理完 {ent} 个知识节点和 {edges} 条关系边，脑子更清亮啦~"
            )
        };
        self.emit_bubble(&msg, "active_happy").await;
        msg
    }

    async fn emit_bubble(&self, text: &str, mood: &str) {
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

    pub fn paths(&self) -> &PetPaths {
        &self.paths
    }
}

fn detect_project_stack(p: &Path) -> &'static str {
    let has_rust = p.join("Cargo.toml").exists() || p.join("kernel/Cargo.toml").exists();
    let has_swift = p.join("Package.swift").exists() || p.join("macos-shell/Package.swift").exists();
    if has_rust && has_swift {
        "Rust+Swift"
    } else if has_rust {
        "Rust"
    } else if has_swift {
        "Swift"
    } else if p.join("package.json").exists() {
        "TypeScript/Web"
    } else if p.join("pyproject.toml").exists() || p.join("requirements.txt").exists() {
        "Python"
    } else if p.join("go.mod").exists() {
        "Go"
    } else {
        "Project"
    }
}

/// Safely reads a concise non-sensitive description from README.md / Cargo.toml / package.json.
/// Strictly ignores `.env`, secrets, keys, and large files.
fn extract_safe_project_summary(p: &Path) -> String {
    // 1. Try README.md / readme.md first heading + first descriptive line
    for name in ["README.md", "readme.md", "README.txt"] {
        let path = p.join(name);
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() < 256 * 1024 {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let mut parts = Vec::new();
                    for line in text.lines().take(24) {
                        let t = line.trim().trim_start_matches('#').trim();
                        if t.is_empty()
                            || t.starts_with("![")
                            || t.starts_with("[![")
                            || t.starts_with("```")
                            || t.starts_with("---")
                            || t.starts_with('<')
                        {
                            continue;
                        }
                        // Basic safety guard against accidental secret lines
                        let tl = t.to_lowercase();
                        if tl.contains("api_key") || tl.contains("secret") || tl.contains("token=") {
                            continue;
                        }
                        parts.push(t.to_string());
                        if parts.len() >= 2 {
                            break;
                        }
                    }
                    if !parts.is_empty() {
                        return parts
                            .join(" - ")
                            .chars()
                            .take(80)
                            .collect::<String>();
                    }
                }
            }
        }
    }

    // 2. Fallback to Cargo.toml description field
    for rel in ["Cargo.toml", "kernel/Cargo.toml"] {
        let path = p.join(rel);
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.lines().take(40) {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("description") {
                    if let Some((_, val)) = rest.split_once('=') {
                        let clean = val.trim().trim_matches('"').trim_matches('\'');
                        if !clean.is_empty() {
                            return clean.chars().take(80).collect();
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback to package.json description field
    let pkg = p.join("package.json");
    if let Ok(text) = std::fs::read_to_string(&pkg) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(desc) = v.get("description").and_then(|d| d.as_str()) {
                if !desc.trim().is_empty() {
                    return desc.trim().chars().take(80).collect();
                }
            }
        }
    }

    String::new()
}

/// Strict privacy filter: NEVER record filenames/folders hinting at finances, IDs, credentials, or personal contracts.
fn is_sensitive_filename(name: &str) -> bool {
    let lower = name.to_lowercase();
    let blocked = [
        "password",
        "passwd",
        "secret",
        "credential",
        "keychain",
        "id_rsa",
        "private",
        "bank",
        "invoice",
        "receipt",
        "salary",
        "tax",
        "passport",
        "baoxiao",
        "报销",
        "发票",
        "密码",
        "身份证",
        "护照",
        "银行",
        "工资",
        "账单",
        "合同",
        "简历",
        "体检",
    ];
    blocked.iter().any(|b| lower.contains(b))
}

/// Scans standard macOS academic/reading directories (`~/Papers`, `~/Zotero`, `~/Calibre Library`,
/// plus safe Spotlight PDF titles inside `$HOME`) — filenames & folder names ONLY, zero secret access!
async fn scan_safe_academic_papers() -> (Vec<String>, Vec<String>) {
    let mut libs: Vec<String> = Vec::new();
    let mut papers: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    let Some(home) = std::env::var("HOME").ok().map(std::path::PathBuf::from) else {
        return (libs, papers);
    };

    // 1. Detect well-known reading / paper directories in $HOME
    for (dir_name, label) in [
        ("Papers", "Papers 学术论文库"),
        ("Zotero", "Zotero 文献管理库"),
        ("Calibre Library", "Calibre 电子书库"),
        ("MinerU", "MinerU PDF 解析工作区"),
    ] {
        let p = home.join(dir_name);
        if p.is_dir() {
            libs.push(label.to_string());
            collect_pdf_titles_recursive(&p, 2, &mut papers, &mut seen, 16);
        }
    }

    // 2. Supplement via fast read-only macOS Spotlight PDF filename index inside $HOME (skipping Library/Caches)
    if let Ok(out) = Command::new("mdfind")
        .args([
            "-onlyin",
            &home.to_string_lossy(),
            "kMDItemContentType == \"com.adobe.pdf\"",
        ])
        .output()
        .await
    {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines().take(120) {
                if papers.len() >= 24 {
                    break;
                }
                if line.contains("/Library/")
                    || line.contains("/.Trash/")
                    || line.contains("/node_modules/")
                    || line.contains("/target/")
                    || line.contains("/backups/")
                {
                    continue;
                }
                let path = Path::new(line);
                if let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) {
                    let clean = stem.trim().to_string();
                    if clean.chars().count() < 4 || is_sensitive_filename(&clean) {
                        continue;
                    }
                    // Skip noisy administrative forms/attachments when collecting academic interests
                    if clean.starts_with("附件") || clean.starts_with("tmp") {
                        continue;
                    }
                    if seen.insert(clean.to_lowercase()) {
                        papers.push(clean.chars().take(72).collect());
                    }
                }
            }
        }
    }

    (libs, papers)
}

fn collect_pdf_titles_recursive(
    dir: &Path,
    depth: usize,
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
    max_items: usize,
) {
    if out.len() >= max_items {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if out.len() >= max_items {
            break;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with('.') || is_sensitive_filename(&name) {
            continue;
        }
        if p.is_dir() && depth > 0 {
            collect_pdf_titles_recursive(&p, depth - 1, out, seen, max_items);
        } else if p.is_file() {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if matches!(ext.as_str(), "pdf" | "epub" | "md") {
                if let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().to_string()) {
                    let clean = stem.trim().to_string();
                    if clean.chars().count() >= 4 && seen.insert(clean.to_lowercase()) {
                        out.push(clean.chars().take(72).collect());
                    }
                }
            }
        }
    }
}

fn infer_host_domains(
    stacks: &[String],
    dev_apps: &[String],
    projects: &[(String, String, String, String)],
    workspace_topics: &[String],
    academic_libs: &[String],
    sample_papers: &[String],
) -> Vec<String> {
    let all_text = format!(
        "{} {} {} {} {} {}",
        stacks.join(" "),
        dev_apps.join(" "),
        projects
            .iter()
            .map(|(n, s, d, _)| format!("{n} {s} {d}"))
            .collect::<Vec<_>>()
            .join(" "),
        workspace_topics.join(" "),
        academic_libs.join(" "),
        sample_papers.join(" ")
    )
    .to_lowercase();

    let mut facets: Vec<String> = Vec::new();
    if all_text.contains("cryo")
        || all_text.contains("motioncor")
        || all_text.contains("tifmrc")
        || all_text.contains("tifview")
        || all_text.contains("electron microscopy")
        || all_text.contains("electron-microscopy")
        || all_text.contains("ultrathin")
        || all_text.contains("subtomogram")
        || all_text.contains("fib")
    {
        facets.push("冷冻电镜 (Cryo-ET/Cryo-EM) 与电子显微成像科研及工具开发".to_string());
    }
    if all_text.contains("fibroblast")
        || all_text.contains("murine")
        || all_text.contains("skin")
        || all_text.contains("morphological")
        || all_text.contains("cell")
        || all_text.contains("protein")
        || all_text.contains("biology")
        || all_text.contains("生物")
    {
        facets.push("生命科学 / 细胞与组织生物学论文研究".to_string());
    }
    if all_text.contains("中国科学院")
        || all_text.contains("研究生")
        || all_text.contains("zotero")
        || all_text.contains("papers 学术论文库")
        || all_text.contains("thesis")
    {
        facets.push("学术科研工作者 / 硕博研究背景".to_string());
    }
    if all_text.contains("rust")
        || all_text.contains("wgpu")
        || all_text.contains("swift")
        || all_text.contains("agent")
    {
        facets.push("Rust/GPU 科学可视化与 AI Agent 系统构建者".to_string());
    }
    if all_text.contains("chatcoc")
        || all_text.contains("dnd")
        || all_text.contains("cyberpunk")
        || all_text.contains("socialsim")
        || all_text.contains("规则书")
    {
        facets.push("跑团 (TRPG) 与世界观沙盒爱好者".to_string());
    }

    if facets.is_empty() {
        facets.push("跨学科研究者与软件构建者".to_string());
    }
    facets
}

#[cfg(test)]
mod interest_diversity_tests {
    use super::*;

    fn cand(topic: &str, family: &str) -> InterestCandidate {
        InterestCandidate {
            url: format!("https://example.org/{topic}"),
            topic: topic.to_string(),
            family: family.to_string(),
            weight: 1.0,
        }
    }

    #[test]
    fn family_detection_recognises_whales_and_others() {
        assert_eq!(interest_family_of("深海鲸歌与海洋声学"), "ocean");
        assert_eq!(interest_family_of("Black hole thermodynamics"), "space");
        assert_eq!(interest_family_of("发酵食物的微生物魔法"), "food");
        assert_eq!(interest_family_of("important plant facts"), "plants");
        assert_eq!(interest_family_of("随便看看"), "misc");
    }

    #[test]
    fn catalog_is_broad_and_no_family_dominates() {
        let mut counts = std::collections::HashMap::new();
        let catalog = InterestCatalog::embedded_default();
        for s in &catalog.seeds {
            *counts.entry(s.family.as_str()).or_insert(0usize) += 1;
            assert!(catalog.families.iter().any(|f| f.id == s.family), "unknown family {}", s.family);
        }
        assert!(counts.len() >= 12);
        let max = *counts.values().max().unwrap();
        assert!(max as f64 / catalog.seeds.len() as f64 <= 0.15);
    }

    fn host_of(url: &str) -> &str {
        url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("")
    }

    #[test]
    fn evolved_interests_are_searched_on_varied_engines() {
        let catalog = InterestCatalog::embedded_default();
        let engs = &catalog.search_engines;
        assert!(search_url_for(&[], "x", 0.5).is_none());
        let mut engines = std::collections::HashSet::new();
        for k in 0..40 {
            let url = search_url_for(engs, "安提基特拉机械：古希腊的计算机", k as f64 / 40.0).unwrap();
            assert!(url.ends_with(&percent_encode_query("安提基特拉机械")), "{url}");
            assert!(excursion_topic_hint(engs, &url, "安提基特拉机械").contains(" · "));
            engines.insert(host_of(&url).to_string());
        }
        assert_eq!(engines.len(), engs.len());
        assert_eq!(excursion_topic_hint(engs, "https://sspai.com/", "少数派"), "少数派");
    }

    #[test]
    fn simulated_excursions_visit_many_different_sites() {
        let catalog = InterestCatalog::embedded_default();
        let cands: Vec<InterestCandidate> = catalog
            .seeds
            .iter()
            .map(|s| InterestCandidate { url: s.url.clone(), ..cand(&s.topic, &s.family) })
            .chain(["座头鲸", "合成器", "蘑菇"].iter().enumerate().map(|(i, t)| InterestCandidate {
                url: search_url_for(&catalog.search_engines, t, i as f64 / 3.0).unwrap(),
                weight: 1.2,
                ..cand(t, &interest_family_of(t))
            }))
            .collect();
        let mut recent: Vec<(String, String)> = Vec::new();
        let mut hosts = std::collections::HashSet::new();
        for _ in 0..300 {
            let i = choose_interest_candidate(&cands, &recent, random_unit()).unwrap();
            let c = &cands[i];
            hosts.insert(host_of(&c.url).to_string());
            recent.insert(0, (c.topic.clone(), c.family.clone()));
            recent.truncate(14);
        }
        assert!(hosts.len() >= 4, "only {} hosts visited: {hosts:?}", hosts.len());
    }

    #[test]
    fn recently_visited_family_is_strongly_avoided() {
        let cands = vec![cand("鲸歌", "ocean"), cand("黑洞", "space"), cand("甲骨文", "language")];
        let recent = vec![("鲸歌".to_string(), "ocean".to_string())];
        let mut ocean_picks = 0;
        for k in 0..1000 {
            let roll = k as f64 / 1000.0;
            if choose_interest_candidate(&cands, &recent, roll) == Some(0) {
                ocean_picks += 1;
            }
        }
        // weight 1*0.35*0.15*0.05 vs 1+1 → well under 1%
        assert!(ocean_picks < 10, "ocean picked {ocean_picks}/1000");
    }

    #[test]
    fn simulated_excursions_spread_over_many_families() {
        let catalog = InterestCatalog::embedded_default();
        let cands: Vec<InterestCandidate> = catalog
            .seeds
            .iter()
            .map(|s| cand(&s.topic, &s.family))
            .chain([
                // A strongly-loved evolved whale interest still must not take over.
                InterestCandidate { weight: 1.4, ..cand("鲸鱼迁徙", "ocean") },
                InterestCandidate { weight: 1.4, ..cand("座头鲸", "ocean") },
            ])
            .collect();
        let mut recent: Vec<(String, String)> = Vec::new();
        let mut fams = std::collections::HashMap::new();
        for _ in 0..60 {
            let i = choose_interest_candidate(&cands, &recent, random_unit()).unwrap();
            let c = &cands[i];
            *fams.entry(c.family.clone()).or_insert(0usize) += 1;
            recent.insert(0, (c.topic.clone(), c.family.clone()));
        }
        assert!(fams.len() >= 10, "only {} families visited", fams.len());
        assert!(fams.get("ocean").copied().unwrap_or(0) <= 12);
    }
}
