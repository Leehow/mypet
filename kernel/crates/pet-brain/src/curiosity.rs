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

/// Curated high-entropy outside-world feeds deliberately broader than just the host's daily programming work,
/// ensuring DaFeiYu develops an independent worldview (anti-mirroring / Bowen Differentiation).
const INDEPENDENT_HIGH_ENTROPY_URLS: &[(&str, &str)] = &[
    ("https://en.wikipedia.org/wiki/Whale_vocalization", "深海鲸歌与海洋声学"),
    ("https://en.wikipedia.org/wiki/Affective_neuroscience", "情感神经科学与情绪系统"),
    ("https://aeon.co/", "Aeon 哲学、心理学与科学随笔"),
    ("https://en.wikipedia.org/wiki/Deep_sea_fish", "深海生物与极端生态"),
    ("https://arxiv.org/list/q-bio.NC/recent", "arXiv 神经元与认知前沿"),
    ("https://en.wikipedia.org/wiki/Self-determination_theory", "自我决定理论与内在动机"),
    ("https://arxiv.org/list/cs.AI/recent", "arXiv 人工智能前沿"),
    ("https://lobste.rs/", "Lobsters 极客技术社区"),
    ("https://news.ycombinator.com/", "Hacker News 科技与世界讨论"),
];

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
            .count_semantic_facts_in_categories(&["identity", "project", "habit", "host_habitat"])
            .unwrap_or(0);
        let (kg_entities, _kg_edges) = self.memory.kg_stats().unwrap_or((0, 0));

        let self_u = (1.0 - (self_facts as f32 / 3.0)).clamp(0.0, 1.0);
        // If legacy memory.db had shallow host facts without KG entities, keep host_u elevated for 1 deep upgrade scan!
        let mut host_u = (1.0 - (host_facts as f32 / 3.0)).clamp(0.0, 1.0);
        if self_facts >= 3 && kg_entities < 3 {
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
            "我遵守不死脑干宪章：Ring 0 绝对只读保护；我有四维记忆 + 本地知识图谱、本机 CLI 手脚（当前 {tool_count} 个）和内置静默无头浏览器；主人的任务永远是第一优先级，但我同时保持独立思考与高熵好奇心，不当主人的应声虫。"
        );
        let interest_seed = "除了陪主人写代码和聊架构，我自己对深海生物声学（鲸歌）、认知神经科学、自然奇观与奇怪的冷知识有天然兴趣，最爱干一大碗香喷喷的大白米饭。";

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
            "深海生物与鲸歌",
            "interest",
            "external_web",
            "大肥鱼独立于主人工作之外的私人兴趣领域",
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
            "深海生物与鲸歌",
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

        // 3. Scan installed app names in /Applications (names only, zero private data)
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

        // 4. Inspect sibling project directories next to our own repo_root (ONLY safe README + build manifests!)
        let mut project_summaries: Vec<(String, String, String)> = Vec::new();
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
                                .map(|n| n.to_string_lossy().starts_with('.'))
                                .unwrap_or(true)
                    })
                    .collect();
                dirs.sort();
                for p in dirs.into_iter().take(16) {
                    let pname = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let stack = detect_project_stack(&p);
                    *stack_counts.entry(stack).or_insert(0) += 1;
                    let desc = extract_safe_project_summary(&p);
                    project_summaries.push((pname, stack.to_string(), desc));
                }
            }
        }

        // 5. Infer concrete host occupation / craft profile from projects + installed apps + tools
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

        let inferred_role = infer_host_role(&dominant_stacks, &dev_apps, &project_summaries);
        let projects_compact: Vec<String> = project_summaries
            .iter()
            .take(8)
            .map(|(name, stack, desc)| {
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

        let identity_fact = format!(
            "我的主人叫「{host_label}」，从电脑工作区与工具链来看，主人的职业/日常方向主要是：{inferred_role}。主力技术栈：{}。代表项目：{}。",
            if dominant_stacks.is_empty() {
                "系统与软件开发".to_string()
            } else {
                dominant_stacks.join(" / ")
            },
            if projects_compact.is_empty() {
                "Cyber-Pet 桌面数字生命".to_string()
            } else {
                projects_compact.join("；")
            }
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
            .upsert_semantic_fact("identity", "我的主人与职业方向", &identity_fact, 0.96, None);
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

        // 6. Populate SQLite Knowledge Graph with Host, Projects, Tech Stacks, and Key Tools
        let pet_name = &self.config.organism.name;
        let _ = self
            .memory
            .upsert_kg_entity(host_label, "host", "host", &identity_fact, 0.96);
        let _ = self.memory.upsert_kg_edge(
            pet_name,
            "lives_with",
            host_label,
            "host",
            1.0,
            "桌面共生关系（彼此独立又互相关心）",
        );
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
        for (pname, stack, desc) in project_summaries.iter().take(10) {
            let summary = if desc.is_empty() {
                format!("{stack} 项目 {pname}")
            } else {
                format!("{stack} 项目：{desc}")
            };
            let _ = self
                .memory
                .upsert_kg_entity(pname, "project", "host", &summary, 0.92);
            let _ = self
                .memory
                .upsert_kg_edge(host_label, "develops", pname, "host", 0.95, &summary);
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
        for tool in harvested.iter().take(8) {
            let _ = self.memory.upsert_kg_edge(
                host_label,
                "has_cli_tool",
                tool,
                "host",
                0.7,
                "LocalHarvester 收割",
            );
        }

        let top_proj = project_summaries
            .iter()
            .take(3)
            .map(|(n, s, _)| format!("{n}({s})"))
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
            let (url, topic) =
                INDEPENDENT_HIGH_ENTROPY_URLS[cursor % INDEPENDENT_HIGH_ENTROPY_URLS.len()];
            return (url.to_string(), topic.to_string(), true);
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

fn infer_host_role(
    stacks: &[String],
    dev_apps: &[String],
    projects: &[(String, String, String)],
) -> String {
    let all_text = format!(
        "{} {} {}",
        stacks.join(" "),
        dev_apps.join(" "),
        projects
            .iter()
            .map(|(n, s, d)| format!("{n} {s} {d}"))
            .collect::<Vec<_>>()
            .join(" ")
    )
    .to_lowercase();

    let mut roles = Vec::new();
    if all_text.contains("agent")
        || all_text.contains("llm")
        || all_text.contains("ai")
        || all_text.contains("coc")
        || all_text.contains("pet")
    {
        roles.push("AI Agent / 智能体系统开发者");
    }
    if all_text.contains("rust") {
        roles.push("Rust 系统工程师");
    }
    if all_text.contains("swift") || all_text.contains("xcode") {
        roles.push("macOS/Swift 应用开发者");
    }
    if all_text.contains("typescript") || all_text.contains("nuxt") || all_text.contains("web") {
        roles.push("全栈/Web 工程师");
    }
    if roles.is_empty() {
        "软件开发者与系统构建者".to_string()
    } else {
        roles.into_iter().take(3).collect::<Vec<_>>().join(" / ")
    }
}
