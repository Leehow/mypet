<div align="center">

<img src="assets/reference_dafeiyu.jpg" alt="大肥鱼 Cyber-Pet" width="132" style="border-radius: 26px;" />

# 🐳 大肥鱼 · Cyber-Pet (`mypet`)

**住进 macOS 桌面的仿生自进化数字生命体**

*A macOS-native Bionic Digital Lifeform & Autonomous Desktop Companion built with Rust + SwiftUI*

[![License](https://img.shields.io/badge/License-Apache_2.0-2d76f5.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/macOS-14%2B%20(Apple%20Silicon%20%2F%20Intel)-000000.svg?logo=apple)](#快速开始)
[![Rust](https://img.shields.io/badge/Kernel-Rust%202024%20(10%20Crates)-dea584.svg?logo=rust)](#系统架构)
[![SwiftUI](https://img.shields.io/badge/Shell-SwiftUI%20%2B%20AppKit-f05138.svg?logo=swift)](#系统架构)
[![OpenAI Compatible](https://img.shields.io/badge/LLM-OpenAI%20Compatible%20First-10a37f.svg)](#模型与联网配置完全解耦零绑定)

</div>

---

**大肥鱼（Cyber-Pet）** 不是一个套壳聊天框，而是一只真正「活」在 macOS 桌面上的**仿生数字生命体**。

她由 **SwiftUI 轻量躯壳 + Rust 多 Crate 守护进程（不死脑干 + 可热替换内核）** 驱动，拥有模拟真实人类生理节律的**神经内分泌 × 60Hz 心电 (ECG/HRV) × 双过程睡眠系统**、**四维混合记忆与五模型知识图谱**、**10 位 AI 娘 × 每位 100 组精细表情（共 1,000 组）**、**内置静默无头浏览器 + Skills 检索体系**、**桌面感知与 CUA / 终端协作能力**，以及能在夜间 REM 梦境中把白天自写脚本自动升级为原生工具的 **Seatbelt 沙盒工坊（DreamForge）**。

> **完全开源、开箱即用、不绑定任何私有模型或工具**：只需填写任意 **OpenAI 兼容 API**（OpenAI / DeepSeek / 通义千问 / OpenRouter / 本地 Ollama 等）即可获得完整的对话、多模态识图、无头联网搜索、桌面感知与陪伴体验。

---

## ✨ 界面与视觉预览

### 1. 10 位 AI 娘完整外观 · 共 1,000 组精细表情
支持右键或设置页秒切 10 位角色形象，透明悬浮窗像素级 Alpha 点击穿透，不挡工作窗口：

![10 位 AI 娘完整外观形象](docs/screenshots/skins-showcase.png)

### 2. 100 组上下文自适应情绪表情系统
结合 Lövheim 三维单胺情绪立方与 System-1 秒级情绪判定，摸头、投喂、科研、熬夜、被夸或被吐槽都会自动切换贴合当下的神态与动作：

![大肥鱼 100 组情绪表情系统](docs/screenshots/expressions-gallery.png)

### 3. 神经内分泌 × 实时心电 (ECG/HRV) × 真实历史睡眠监测
实时模拟 28 天生理周期激素波动、昼夜节律、60Hz Lead-II 心电波形与迷走神经 HRV 联动（思考/联网/CUA/梦境锻造任务会真实拉高心率与负荷，结束后按迷走韧性平滑回落），并实录过去 24h 的 Wake / Drowsy / N1–N3 / REM 睡眠阶段与精力曲线：

![神经内分泌 × 心跳与睡眠监测](docs/screenshots/endocrine-ecg-dashboard.jpg)

### 4. OpenAI 兼容优先设置中心（零门槛配置，热重载生效）
首屏直接配置任意 `/v1/chat/completions` 兼容模型（内置 OpenAI / DeepSeek / 通义千问 / OpenRouter / JellyToken / 本地 Ollama 快捷预设与连通性测试）；进阶引擎（Grok CLI / OpenCode Go）与可选 Jev 加速收纳在折叠区中：

![模型与账号设置中心](docs/screenshots/settings-openai-first.jpg)

---

## 🧠 核心特性一览

| 模块 | 亮点说明 |
| --- | --- |
| **🫀 仿生神经内分泌与心跳睡眠** | ATP 体力 + 腺苷困意双过程睡眠、28 天生理激素周期、肠-脑代谢（血糖 / Ghrelin / GLP-1）与贝壳币小卖部、60Hz Lead-II 心电节律与 HRV 自主神经联动、8 维内在动机与独立人格稳态（反附和、不盲从）。 |
| **🎭 10 位 AI 娘 × 1,000 组表情** | 像素级 Alpha 点击穿透悬浮窗、双击唤起磨砂输入胶囊、支持 `Cmd+V` 粘贴截图（端侧 Vision OCR + 多模态视觉模型直读）、拖拽文件即时签发只读沙盒凭证 (`CapabilityTicket`)、支持开机自动启动（默认开启）。 |
| **🔌 OpenAI 兼容优先 & Jev 解耦** | 任意 OpenAI 兼容 API（含本地 Ollama / vLLM）开箱即用；System-1 决策/筛选引擎实现 **`TypeSafe Jev (~0.3s) → 当前大模型 JSON 替代 → 本地启发式 (0ms)`** 三级解耦，没有 Jev 也能完整运行。 |
| **🌐 内置无头浏览器搜索 + Skills** | 零 Grok 依赖的实时联网体系：**LLM 构造检索词 → 内置静默 CDP 无头浏览器多引擎检索（Bing / DuckDuckGo / Baidu / Wikipedia / Hacker News / arXiv） → Jev/LLM 筛选 Top 候选 → 独立标签页并发精读 → 登录墙过滤 → 主模型流式生成带出处回复**；支持在 `~/.pet/workbench/skills/*/SKILL.md` 热扩展自定义技能。 |
| **🧩 四维混合记忆 + 五模型图谱** | SQLite WAL + FTS5 + 稠密向量 RRF 混合检索 + Zstd 情景压缩 + NREM 慢波睡眠记忆蒸馏；区分「真实经历 / 梦境反思 / 虚构梦境」三域隔离，虚构梦境绝不污染真实记忆。 |
| **🛠️ 桌面感知 (CUA)、终端与梦境工坊** | 分级隐私防火墙保护的 L0–L2 桌面窗口感知与中文 Vision OCR；支持安全终端命令执行、PDF/PPTX 插图自动提取内联预览；高危命令自动弹出拟人化签字单 (`Sign-Off Slip`)；夜间 REM 睡眠可将高频沙盒脚本验证后自动编译固化为原生 Rust/Wasm 工具。 |
| **📱 手机端远程控制 (DeepWood)** | 内核主动拨出 WSS 中继，无需公网 IP 或开端口，扫码即可在手机与本机大肥鱼实时对话、审批签字单、查看生理状态并让她通过 CUA/终端协助查看电脑情况。 |
| **🔊 可选语音播报 & 互动音效** | 内置摸头/投喂/冒泡轻柔互动音效，可选接入 TTS 合成并自动本地缓存萌句实现 0ms 秒播。 |

---

## 🏗️ 系统架构

采用 **Ring 0 冻结脑干 + Ring 1 可塑器官 + Ring 2 外挂技能** 的分层守护架构，前端 SwiftUI 躯壳通过 Unix Domain Socket (`~/.pet/run/stem.sock`) 与 Rust 脑干保持全双工流式通信：

```mermaid
flowchart LR
    subgraph Shell["macos-shell (SwiftUI + AppKit)"]
        UI["悬浮窗 / 1000 表情精灵 / 气泡流式 Markdown"]
        Senses["L0-L2 桌面感知 & 隐私防火墙 / 拖拽授权"]
        Dash["设置中心 / ECG 睡眠监测 / 聊天记录 / 小卖部"]
    end

    subgraph Ring0["Ring 0 · 冻结脑干 (pet-stem / pet-spine / pet-guard)"]
        Stem["pet-stem 守护进程 (蓝绿热切脑 & 秒级回滚)"]
        Bus["NeuralBus + BloodBlackboard + Seatbelt 沙盒裁判"]
    end

    subgraph Ring1["Ring 1 · 仿生内核 (pet-kernel)"]
        Endo["pet-endocrine\n内分泌 / ECG-HRV / 双过程睡眠 / 8维动机"]
        Mem["pet-memory\nSQLite WAL + FTS5 + 向量 RRF + 五模型图谱"]
        Brain["pet-brain\nReAct 主脑 / 三级决策 (Jev↔LLM↔规则) / Skills"]
        Limbs["pet-limbs\n静默 CDP 无头浏览器 / 终端 / CUA / DreamForge"]
    end

    subgraph Ring2["Ring 2 · 开放扩展 (~/.pet/workbench/)"]
        Skills["skills/*/SKILL.md 热加载技能"]
        Tools["tools/ 白天脚本 → 夜间 REM Rust/Wasm 工具"]
    end

    Shell <-->|"stem.sock 全双工帧"| Stem
    Stem <--> Bus
    Bus <--> Endo
    Bus <--> Mem
    Bus <--> Brain
    Brain <--> Limbs
    Brain -.-> Skills
    Limbs -.-> Tools
```

### 目录结构

```text
.
├── macos-shell/                    # macOS 14+ 原生 SwiftUI + AppKit 客户端 (SwiftPM)
│   └── Sources/CyberPetShell/
│       ├── Window/                 # PetPanel 像素穿透、右键菜单、拖拽授权
│       ├── Renderer/               # 10 皮肤 × 100 表情动画、流式气泡、ECG 面板、小卖部、设置中心
│       ├── Senses/                 # PrivacyFirewall、L0–L2 桌面窗口感知与 Vision OCR
│       ├── Audio/                  # 互动音效与可选 TTS 语音缓存播放
│       └── Bridge/                 # stem.sock 全双工客户端、ConfigManager、开机自启管理
├── kernel/                         # Rust 2024 多 Crate 核心工作区
│   ├── crates/
│   │   ├── pet-spine/              # [Ring 0] 神经总线、血液黑板、IPC 协议、配置结构
│   │   ├── pet-guard/              # [Ring 0] Seatbelt 动态沙盒策略、APFS 零拷贝克隆裁判
│   │   ├── pet-stem/               # [Ring 0] 不死脑干守护进程、蓝绿热切脑与秒级回滚
│   │   ├── pet-endocrine/          # [Ring 1] 双过程睡眠、激素周期、ECG/HRV 自主神经、肠-脑代谢、基因组
│   │   ├── pet-memory/             # [Ring 1] 四维混合记忆、五模型知识图谱、记忆域隔离、NREM 巩固
│   │   ├── pet-limbs/              # [Ring 1] 静默 CDP 无头浏览器搜索/精读、终端、CUA、DreamForge
│   │   ├── pet-brain/              # [Ring 1] 对话主脑、解耦 Jev/LLM 决策引擎、Skills 路由、无头搜索管线
│   │   ├── pet-evolver/            # [Ring 1] Crucible 影子分支自进化闭环
│   │   ├── pet-kernel/             # [Ring 1] 内核主循环、持久化、小卖部钱包、DeepWood 远程桥接
│   │   └── pet-ctl/                # CLI 调试与控制客户端 (`petctl`)
│   └── tests/golden_replays/       # [Ring 0] 23 项锁定历史黄金回归测试集
├── web-remote/                     # 手机端远程控制轻量 Web UI（对话 + 状态与遥控）
├── proto/                          # 跨语言 IPC 协议文档与 JSON Schema
├── docs/screenshots/               # 界面截图与展示图集
├── assets/                         # 参考立绘、动画帧与视频种子
└── scripts/                        # 一键打包签名 (`package-app.sh`) 与开发脚本
```

---

## 🚀 快速开始

### 环境要求
- **macOS 14.0 (Sonoma) 或更高版本**（推荐 Apple Silicon）
- **Xcode Command Line Tools**（Swift 5.10+）与 **Rust Toolchain**（`rustup`，Rust Edition 2024）
- 本机安装 Google Chrome / Chromium / Edge / Brave（供内置静默无头浏览器使用；未安装时会自动退回轻量 HTTP 解析）

### 方式 A：一键打包并打开独立 macOS 应用（推荐）

```bash
git clone https://github.com/Leehow/mypet.git
cd mypet
./scripts/package-app.sh --install
open "/Applications/大肥鱼.app"
```

- **开箱即活**：双击 `大肥鱼.app` 后会自动拉起内置的 `pet-stem` + `pet-kernel`，无需在终端手动启动任何守护进程。
- **首次启动引导**：第一次打开自动弹出设置窗口，直接填入任意 **OpenAI 兼容 API**（或本地 Ollama）并点击 **「测试连通」→「保存并唤醒大肥鱼」** 即可开始对话。
- **开机自动启动**：默认开启，可在设置页 **「陪伴与权限」** 中一键开关。

### 方式 B：命令行开发模式

```bash
./scripts/install-runtime.sh
./scripts/dev.sh
```

---

## ⚙️ 模型与联网配置（完全解耦，零绑定）

所有配置保存在 `~/.pet/live/config.toml`（权限 `0600`），修改后在设置页点 **「保存并热重载」** 立即生效：

1. **OpenAI 兼容接口（`openai-compat`，首推默认）**
   - 支持任意标准 `/v1/chat/completions` 网关：OpenAI、DeepSeek、通义千问、OpenRouter、JellyToken、本地 Ollama (`http://127.0.0.1:11434/v1`) / vLLM 等。
   - 也支持从环境变量自动读取：`PET_LLM_API_KEY` / `OPENAI_API_KEY` / `PET_LLM_BASE_URL` / `OPENAI_BASE_URL`。
2. **联网检索方式（`web_search_mode`：`auto` / `headless` / `grok` / `off`）**
   - 默认 `auto`：非 Grok 引擎下自动使用**内置静默无头浏览器 + Skills 检索管线**（Bing / DuckDuckGo / Baidu / Wikipedia / Hacker News / arXiv 多引擎级联），并发打开精选网页精读正文，绝不打扰前台浏览器。
3. **System-1 决策与筛选引擎（`decision_backend`：`auto` / `llm` / `jev` / `heuristic`）**
   - 负责搜索结果候选筛选、抓取网页质量过滤、技能路由、冲浪选链与意图分诊。
   - 填了 `JEV_API_KEY` 时走 TypeSafe Jev (~0.3s)；**不填时自动由你当前配置的大模型做结构化 JSON 筛选替代**（无需额外账号），离线时自动退回本地启发式规则。
4. **更多进阶引擎（折叠选项，完全可选）**
   - 设置页「更多模型选项」折叠栏中还保留了对 **Grok CLI (`grok-cli`)** 与 **OpenCode Go (`opencode-go`)** 的原生支持。
5. **闲逛冲浪的兴趣来源（`~/.pet/live/interest_sources.toml`）**
   - 大肥鱼闲时自己上网逛的兴趣分类、起点网址和搜索引擎都在这个文件里，首次启动时自动生成默认版本（模板见 `kernel/crates/pet-brain/assets/interest_sources.toml`）。
   - 直接编辑保存即可，她下一次出门逛时就会读到新内容，**无需重新编译或重启**；文件写错时会保留上一个可用版本并在内核日志里告警，删掉文件则下次启动恢复默认。

---

## 🧩 扩展自定义 Skills

大肥鱼内置 4 个零配置原生搜索技能（`web-search`、`academic-search`、`tech-radar`、`wiki-lookup`），同时支持 **Markdown Skill 热发现**。

只需在 `~/.pet/workbench/skills/<your-skill>/SKILL.md` 放入带 YAML frontmatter 的说明文件，即可被决策引擎自动路由并按需渐进式加载：

```markdown
---
name: 论文速读助手
description: 当主人让我总结科研论文结构、实验设计与局限性时启用
triggers: [论文总结, paper review, 实验设计]
---

请按「核心问题 → 关键方法 → 实验亮点 → 潜在局限」四个自然段用轻松口吻总结，避免机械罗列。
```

---

## 💻 CLI 调试与控制 (`petctl`)

```bash
# 查看实时生理黑板快照 (JSON)
./kernel/target/release/petctl --json status

# 对话 / 附带拖拽授权文件凭证
./kernel/target/release/petctl chat "帮我搜一下 Rust 2024 有哪些新特性"
./kernel/target/release/petctl chat "分析这个文件" --attach ./README.md

# 一键热切换思考引擎
./kernel/target/release/petctl model openai-compat
./kernel/target/release/petctl model auto

# 触发无头浏览器静默冲浪 / 投喂 / 哄睡 / 实时事件流
./kernel/target/release/petctl surf https://news.ycombinator.com/
./kernel/target/release/petctl feed hot_cocoa
./kernel/target/release/petctl --json watch

# 离线直查四维记忆库与工具表
./kernel/target/release/petctl --json memory search "Rust"
./kernel/target/release/petctl --json memory tools

# DeepWood 远程控制（开关 / 状态 / 换房作废旧链接）
./kernel/target/release/petctl remote on
./kernel/target/release/petctl remote status
./kernel/target/release/petctl remote rotate
```

---

## 🧪 运行测试

```bash
# Rust 全量单元测试 + Ring 0 23 项黄金回归测试
cd kernel && cargo test --workspace

# macOS SwiftUI 壳层编译验证
cd macos-shell && swift build
```

---

## 🔒 隐私与安全边界

- **本地优先**：对话历史、四维记忆、知识图谱、生理记录均存储在本地 `~/.pet/live/`，配置文件与凭据强制 `0600` 权限。
- **隐私防火墙**：密码管理器（1Password / Keychain 等）与网银/敏感域名自动进入视觉与无头浏览器黑名单；私有目录（`.ssh` / `.gnupg` / `Private` / `Finance` 等）默认禁止自主扫描。
- **最小权限沙盒**：自研脚本在 macOS Seatbelt 沙盒内运行，文件访问需单次限时只读 `CapabilityTicket`；高危终端命令与保守模式下的源码变更均需人类点击 **签字单 (`Sign-Off Slip`)** 批准。
- **静默无头隔离**：内置无头浏览器使用独立配置目录 `~/.pet/workbench/browser-profile`，绝不读取用户日常浏览器 Cookie，也绝不抢占鼠标与窗口焦点。

---

## 📄 开源协议

本项目基于 **[Apache License 2.0](LICENSE)** 开源。欢迎提交 Issue、PR、新皮肤包或自定义 Skills！

```text
Copyright 2026 Leehow
Licensed under the Apache License, Version 2.0
```
