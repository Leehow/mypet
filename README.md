# Cyber-Pet · 桌面仿生自进化数字生命体

寄生于 macOS (14+) 桌面环境、采用 **SwiftUI 轻量躯壳 + Rust 多 Crate 守护进程** 构建的仿生自进化数字生命体（Cyber-Organism）。内置低功耗多级桌面感知漏斗、基于内分泌双过程代谢的自主作息/排班/激素与饮食系统、四维本地混合记忆引擎、内置静默无头浏览器（CDP Headless Chrome）、日间脚本→夜间 Rust/Wasmtime 梦境打铁流水线，以及双物理隔离沙箱（Workbench & Crucible）驱动的 `agy` 源码外科手术自进化闭环。

## 架构总览

| 架构环级 | 模块归属 | 自进化权限 | 核心职责 |
| --- | --- | --- | --- |
| **Shell 躯壳层** | `macos-shell` (SwiftUI) | 宿主维护 | 透明像素级 Alpha 点击穿透悬浮窗、120Hz 仿生动画、L0–L2 视觉感知漏斗与隐私防火墙、拖拽投喂授权 (`CapabilityTicket`)、幽灵爪子 CUA 避让、待签字确认单 |
| **Ring 0 冻结脑干** | `pet-stem` / `pet-spine` / `pet-guard` / `tests/golden_replays` | 内核级只读写锁 | 独占 `stem.sock` 维持前端长连接、蓝绿热切脑与 30 分钟术后排异 1 秒熔断回滚、神经事件总线与血液状态黑板、Seatbelt 动态沙箱与 APFS 零拷贝克隆裁判 |
| **Ring 1 可塑器官** | `pet-endocrine` / `pet-memory` / `pet-brain` / `pet-limbs` / `pet-evolver` / `pet-kernel` | 允许 `agy` 在 Crucible 影子分支重构 | ATP+腺苷双过程作息与 `GlandPlugin` 腺体宿主、SQLite WAL + FTS5 + 向量 RRF 四维记忆、可抢占 ReAct 大脑与元认知痛觉探针、三双手脚（CLI 征用 / DreamForge Wasm / 内置静默无头浏览器 + 协同 CUA） |
| **Ring 2 外挂技能** | `~/.pet/workbench/tools/` | 完全开放读写与重编译 | 日间 Python/Shell 脚本、夜间 REM 睡眠编译固化的 `.wasm` 组件 |

## 目录结构

```text
.
├── macos-shell/                    # SwiftUI 原生客户端 (macOS 14+, SwiftPM)
│   └── Sources/CyberPetShell/
│       ├── Window/                 # PetPanel 像素穿透、DragGrantReceiver 拖拽授权
│       ├── Renderer/               # 120Hz 仿生形态、情绪气泡与生理 HUD、幽灵光标、签字单
│       ├── Senses/                 # PrivacyFirewall、L0–L2 DesktopPerceptionManager
│       └── Bridge/                 # stem.sock 异步双工帧客户端
├── kernel/                         # Rust 核心守护工作区 (Cargo Workspace)
│   ├── crates/
│   │   ├── pet-spine/              # [Ring 0] 神经总线、血液黑板、IPC 帧协议、Trait 与 MockBody
│   │   ├── pet-guard/              # [Ring 0] Workbench/Crucible Seatbelt、APFS clonefile、E-Core QoS、进化裁判
│   │   ├── pet-stem/               # [Ring 0] 不死脑干守护进程、蓝绿热切脑、崩溃秒级回滚
│   │   ├── pet-endocrine/          # [Ring 1] ATP+腺苷双过程 + SoulWeights/DutyRoster/HormoneCycle/MetabolicDiet
│   │   ├── pet-memory/             # [Ring 1] SQLite WAL + FTS5 + 稠密向量 RRF + Zstd 情景压缩与 NREM 巩固
│   │   ├── pet-limbs/              # [Ring 1] LocalHarvester + DreamForge(Wasmtime) + 内置静默无头浏览器(CDP) + DualCUA
│   │   ├── pet-brain/              # [Ring 1] 可抢占 ReAct 主循环、潜意识体感注入、元认知痛觉探针、自主静默冲浪调度
│   │   ├── pet-evolver/            # [Ring 1] 病历打包、APFS 克隆、Git Worktree、agy/Claude/Codex 外科医生适配器
│   │   └── pet-kernel/             # [Ring 1] 可热替换内核主入口
│   └── tests/golden_replays/       # [Ring 0] 锁定只读的历史黄金回归测试集
├── proto/                          # 跨语言 IPC 协议文档与 JSON Schema
└── scripts/                        # 运行时初始化与一键编译启动脚本
```

## 快速启动（直接双击打开「大肥鱼.app」）

### 方式 A：打包并直接打开独立 macOS 应用（推荐）
```bash
./scripts/package-app.sh
open "大肥鱼.app"
```
- **开箱即活**：双击 `大肥鱼.app` 后应用会自动拉起内置的 `pet-stem` + `pet-kernel`，无需手工在终端启动守护进程。
- **首次启动引导（OpenAI 兼容优先，无需 Grok / Jev）**：第一次打开自动弹出「欢迎领养大肥鱼」窗口，首屏直接配置任意 OpenAI 兼容模型（OpenAI / DeepSeek / 通义千问 / OpenRouter / JellyToken / 本地 Ollama 等，自动保存到 `~/.pet/live/config.toml` 并热重载）；Grok CLI、OpenCode Go 与可选 TypeSafe Jev 加速均收纳在下方「更多选项」折叠区中。
- **解耦的联网搜索与 Skills 体系**：没有 Grok 时自动通过内置静默无头浏览器（Bing / DuckDuckGo / Baidu / Wikipedia / Hacker News / arXiv 多引擎级联）+ **Jev 或当前大模型筛选候选网页 + 并发精读正文 + 主模型流式生成**完成实时联网问答；并支持在 `~/.pet/workbench/skills/*/SKILL.md` 热扩展自定义技能。
- **右键大肥鱼**：随时打开设置/模型配置、切换大脑模型、投喂大白米饭/美式/热可可/暖贴、预览 10 位 AI 娘 × 100 组情绪动画、触发静默无头冲浪或调节作息。

### 方式 B：命令行开发模式
```bash
./scripts/install-runtime.sh
./scripts/dev.sh
```

按需编辑 `~/.pet/live/config.toml`，或通过环境变量配置大模型（**OpenAI 兼容接口优先**，可选折叠中的 Grok CLI / OpenCode Go 进阶引擎，支持在右键菜单 / 菜单栏中一键热切换）：
- **OpenAI 兼容模型（`openai-compat`，推荐默认）**：支持任意标准 `/v1/chat/completions` 接口（OpenAI、DeepSeek、通义千问、OpenRouter、JellyToken、本地 Ollama / vLLM 等），读取 `config.toml` 中的 `openai_base_url` / `openai_api_key` / `openai_model` 或环境变量 `PET_LLM_API_KEY` / `OPENAI_API_KEY` / `YUNWU_API_KEY`。
- **解耦的 System-1 决策与筛选（`decision_backend`：`auto` / `llm` / `jev` / `heuristic`）**：负责联网搜索结果筛选、抓取页面过滤、技能路由与自主探索选链；配置了 `JEV_API_KEY` 时走 TypeSafe Jev (~0.3s)，未配置时自动由当前大模型做结构化 JSON 筛选替代（稍慢 1~2s，无需额外账号），离线时自动退回本地启发式规则。
- **解耦的联网检索（`web_search_mode`：`auto` / `headless` / `grok` / `off`）**：在非 Grok 模式下自动走内置无头浏览器检索 + Skills 管线；当已登录 Grok CLI 且当前主引擎为 Grok 时自动叠加原生 `web_search` + `x_search`。
- **更多进阶引擎（折叠选项）**：支持 **Grok 4.7（`grok-cli`）**（复用 `grok login` 登录态）与 **OpenCode Go DeepSeek V4.1 Flash（`opencode-go`）**（不思考极速首字）。

### 2. 一键构建并运行（脑干 + 内核 + macOS 悬浮窗）
```bash
./scripts/dev.sh
```

### 3. CLI 调试与 `agy` 直接操控 (`petctl`)
`petctl` 通过 `~/.pet/run/stem.sock` 与脑干实时通信（支持 `--json` 机器可读输出），既适合人类在终端操控，也适合交给 `agy` 做自动化联调与测试：
```bash
# 查看实时生理黑板快照 (JSON)
./kernel/target/release/petctl --json status

# 对话 / 附带拖拽授权文件凭证
./kernel/target/release/petctl chat "帮我看看今天有什么状态"
./kernel/target/release/petctl chat "分析这个配置" --attach ./README.md

# 一键切换思考引擎 (Grok 4.7 / OpenCode DeepSeek V4.1 Flash / Auto)
./kernel/target/release/petctl model grok-cli
./kernel/target/release/petctl model opencode-go

# 触发内置无头浏览器静默冲浪 / 投喂 / 调节周期 / 实时订阅事件流
./kernel/target/release/petctl surf https://news.ycombinator.com/
./kernel/target/release/petctl feed hot_cocoa
./kernel/target/release/petctl hormone-day 2
./kernel/target/release/petctl --json watch

# 离线直查四维记忆库与工具表
./kernel/target/release/petctl --json memory tools
./kernel/target/release/petctl --json memory search "Rust"

# DeepWood 远程控制（remote.deepwood.cn）
./kernel/target/release/petctl remote on
./kernel/target/release/petctl remote status
./kernel/target/release/petctl remote rotate
```

## DeepWood 远程控制（`remote.deepwood.cn`）

- **纯粹的 DeepWood Host API v2 远程控制台**：大肥鱼内核 (`pet-kernel/src/remote.rs`) 主动拨出 `wss://remote.deepwood.cn/relay/host`（声明 `ui: "dafeiyu"`），手机端页面部署在 `/opt/pipiui-relay/apps/dafeiyu/`（可通过 `./scripts/deploy-remote-ui.sh` 随时更新，无需重启中继）。
- **桌面与手机双向实时同步**：右键大肥鱼 → **📱 DeepWood 远程控制**（或设置 → **远程控制**），或通过 `petctl remote on` / `status` / `rotate` 一键开关、扫码配对或更换新链接（关闭/换房立即作废旧链接，凭据存 `~/.pet/live/remote.json`，权限 `0600`）；支持手机与桌面实时对话同步、查看生理黑板状态、审批待签字确认单、切换大脑模型以及触发投喂 / 静默冲浪 / 作息等动作控制。
- **原生桌面感知与终端协助（零外部 Agent 插件、零全局 Hooks）**：无需安装任何第三方编码 Agent 插件或修改全局 Hooks；通过手机直接给大肥鱼发消息，即可让她借助原生 macOS **桌面感知（CUA）** 与 **终端肢体（Terminal Limb）** 自然查看本机屏幕状态、运行中的应用或终端窗口输出，并提供通用本机协助。

### 4. 运行 Ring 0 黄金回归测试集
```bash
cd kernel && cargo test --workspace
```

## 内置静默无头浏览器特性

桌宠内置基于 **Chrome DevTools Protocol (CDP)** 的静默无头浏览器引擎（`pet-limbs/src/headless_browser.rs`）：
- 自动发现本机 Chrome/Chromium，启动 `--headless=new` 与独立隔离数据目录 `~/.pet/workbench/browser-profile`，**绝不触碰宿主前台浏览器与物理鼠标**。
- 当处于 `IdleBored` 且好奇心上升时，自动在后台悄悄逛技术社区（HackerNews / GitHub Trending / Rust Blog 等），将新发现写入情景记忆，并在宿主非深度专注（`focus_guard < 0.7`）时分享；宿主一旦发消息，通过 Tokio `CancellationToken` 毫秒级挂起当前页面并在任务结束后续看。
- 宿主也可以直接在对话中粘贴任意 `https://...` 链接或点击 HUD 中的「去冲浪」按钮让它静默抓取与总结页面。
