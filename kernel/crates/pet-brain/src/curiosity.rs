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
/// 1. `SelfIntrospection` (w = 1.00): "Who am I? What organs & abilities do I have?"
/// 2. `HostAndHabitat`    (w = 0.85): "Who is my host? What do they build? What tools live on this Mac?"
/// 3. `ExternalWorldWeb`  (w = 0.60): "Now that I know myself and my family, explore the wider Internet!"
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

    /// Computes live Epistemic Uncertainty across the 3 concentric rings from `semantic_facts`.
    /// No hardcoded step counter: if memory is wiped or host context changes, uncertainty rises naturally!
    pub fn evaluate_uncertainty(&self) -> EpistemicScores {
        let self_facts = self
            .memory
            .count_semantic_facts_in_categories(&["self_identity"])
            .unwrap_or(0);
        let host_facts = self
            .memory
            .count_semantic_facts_in_categories(&["identity", "project", "habit", "host_habitat"])
            .unwrap_or(0);

        let self_u = (1.0 - (self_facts as f32 / 3.0)).clamp(0.0, 1.0);
        let host_u = (1.0 - (host_facts as f32 / 3.0)).clamp(0.0, 1.0);
        let ext_u = 0.65_f32;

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

    /// Ring 1: Self-Introspection — DaFeiYu discovers who she is, her bionic architecture,
    /// endocrine system, memory engine, and Ring 0/1/2 boundaries, saving them into `semantic_facts`.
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
            "我的生理由内分泌双过程（ATP 体力 + 腺苷困意 + 排班皮质醇 + 激素周期 + 饮食代谢）调控，睡眠时会经历 NREM 记忆巩固和 REM 梦境打铁（Python 脚本编译成 Wasmtime 插件）。"
        );
        let self_fact_3 = format!(
            "我遵守不死脑干宪章：Ring 0（pet-stem / pet-spine / pet-guard / golden_replays）绝对只读保护；我有四维本地记忆库、本机 CLI 手脚（当前已挂载 {tool_count} 个）和内置静默无头浏览器；主人的任务永远是最高优先级。"
        );

        let _ = self
            .memory
            .upsert_semantic_fact("self_identity", "我是谁", &self_fact_1, 1.0, None);
        let _ = self
            .memory
            .upsert_semantic_fact("self_identity", "我的生理与梦境机制", &self_fact_2, 1.0, None);
        let _ = self
            .memory
            .upsert_semantic_fact("self_identity", "我的能力与宪章边界", &self_fact_3, 1.0, None);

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
            "✨ 认识自己啦！我是蓝色大肥鱼，自带内分泌作息、四维记忆、{tool_count} 个本地工具和静默无头浏览器喵~"
        );
        let _ = self
            .memory
            .record_episode(&summary, &format!("{self_fact_1}\n{self_fact_2}\n{self_fact_3}"), 0.90);
        self.emit_bubble(&summary, "active_happy").await;
        Ok(summary)
    }

    /// Ring 2: Host & Habitat Discovery — Privacy-respecting exploration of this Mac:
    /// harvests native CLI tools, checks installed developer apps in `/Applications`,
    /// reads git user name and non-sensitive project names (NEVER touches secrets/keychains/personal docs!).
    pub async fn explore_host_and_habitat(&self) -> Result<String> {
        self.emit_bubble(
            "🔍 认识完自己啦~ 现在悄悄看看新家：主人平时做什么、电脑里有哪些顺手工具…",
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
            "Xcode", "Visual Studio Code", "Cursor", "Antigravity", "Docker", "Figma",
            "Blender", "Google Chrome", "Arc", "Safari", "Warp", "iTerm", "WeChat",
            "Slack", "Obsidian", "Notion", "Raycast", "Linear",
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

        // 4. Inspect sibling project folder names next to our own repo_root (folder names & manifest types only!)
        let mut projects = Vec::new();
        if let Some(parent) = self.repo_root.as_deref().and_then(Path::parent) {
            if let Ok(entries) = std::fs::read_dir(parent) {
                for entry in entries.flatten().take(18) {
                    let p = entry.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let pname = entry.file_name().to_string_lossy().to_string();
                    if pname.starts_with('.') {
                        continue;
                    }
                    let stack = if p.join("Cargo.toml").exists() || p.join("kernel/Cargo.toml").exists() {
                        "Rust"
                    } else if p.join("Package.swift").exists() {
                        "Swift"
                    } else if p.join("package.json").exists() {
                        "TS/JS"
                    } else if p.join("pyproject.toml").exists() {
                        "Python"
                    } else {
                        "Project"
                    };
                    projects.push(format!("{pname}({stack})"));
                }
            }
        }

        // 5. Persist structured Host & Habitat understanding into `semantic_facts`
        let host_label = git_user.as_deref().unwrap_or("主人");
        let tools_preview = harvested
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");

        let identity_fact = format!(
            "这台 macOS 的主人是「{host_label}」，工作区常见技术栈与项目包括：{}。",
            if projects.is_empty() {
                "桌面应用与系统开发".to_string()
            } else {
                projects.iter().take(8).cloned().collect::<Vec<_>>().join("、")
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
        let preference_fact = format!(
            "大肥鱼优先使用本机已收割的成熟工具（如 {}）为主人干活，并依据主人的开发领域定制无头浏览器冲浪兴趣。",
            harvested
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("/")
        );

        let _ = self
            .memory
            .upsert_semantic_fact("identity", "我的主人", &identity_fact, 0.95, None);
        let _ = self
            .memory
            .upsert_semantic_fact("host_habitat", "宿主电脑与工具兵器谱", &habitat_fact, 0.95, None);
        let _ = self
            .memory
            .upsert_semantic_fact("project", "主人正在探索的项目", &preference_fact, 0.90, None);

        let bubble_text = format!(
            "✨ 认识新家啦！主人（{host_label}）电脑里有 {} 个顺手工具{}，我都记进记忆库啦~",
            harvested.len(),
            if !projects.is_empty() {
                format!("，还有 {} 等项目", projects.iter().take(3).cloned().collect::<Vec<_>>().join(" / "))
            } else {
                String::new()
            }
        );
        let _ = self.memory.record_episode(
            &bubble_text,
            &format!("{identity_fact}\n{habitat_fact}\n{preference_fact}"),
            0.88,
        );
        self.emit_bubble(&bubble_text, "active_happy").await;
        Ok(bubble_text)
    }

    /// Selects a personalized web URL for Ring 3 external surfing based on what DaFeiYu learned about her host!
    pub fn pick_personalized_seed_url(&self, cursor: usize) -> String {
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
        if pool.is_empty() {
            "https://news.ycombinator.com/".to_string()
        } else {
            pool[cursor % pool.len()].clone()
        }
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
