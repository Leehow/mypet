//! Terminal & Local CLI Control Engine (`TerminalTaskEngine`).
//!
//! Empowers DaFeiYu to genuinely control the host's macOS terminal and local CLI toolchain:
//! 1. `terminal_exec`: Execute shell commands directly in `/bin/zsh -lc` with enriched user PATH
//!    (supporting `codex exec --skip-git-repo-check`, `claude -p`, `grok -p`, `git`, `gh`, `tmux`, `cargo`, etc.).
//! 2. `terminal_app_run`: Visibly open or target macOS `Terminal.app` windows/tabs for interactive CLIs/TUIs.
//! 3. `terminal_app_read`: Inspect live scrollback contents & active processes of open `Terminal.app` windows.
//! 4. `terminal_app_send_ctrl_c`: Stop a foreground command in `Terminal.app` when asked.
//!
//! Safety: Every `terminal_exec` / `terminal_app_run` call flows through `LimbSystem::dispatch`, which
//! automatically gates destructive commands (`rm -rf`, `sudo`, `git push --force`, Ring 0 edits, etc.)
//! behind the host's native macOS Sign-Off Slip (`SignOffSlipView`).

use crate::llm::{ChatMessage, LlmClient};
use anyhow::Result;
use pet_limbs::{resolve_in_path, LimbSystem};
use pet_spine::{BodyBridge, KernelMessage, LimbCallRequest};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

const MAX_TERMINAL_STEPS: usize = 4;

#[derive(Clone, Debug)]
pub struct TerminalTaskOutcome {
    pub user_reply: String,
    pub tool_trace: Vec<String>,
    pub total_stamina_spent: f32,
    pub expression_id: String,
    pub summary_detail: String,
}

#[derive(Debug, Deserialize)]
struct PlannedAction {
    action: String,
    #[serde(default)]
    command: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    new_window: Option<bool>,
    #[serde(default)]
    activate: Option<bool>,
    #[serde(default)]
    window_index: Option<u64>,
    #[serde(default)]
    tail_lines: Option<u64>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    reply: String,
}

pub struct TerminalTaskEngine {
    limbs: Arc<LimbSystem>,
    body: Arc<dyn BodyBridge>,
    llm: Arc<LlmClient>,
}

impl TerminalTaskEngine {
    pub fn new(
        limbs: Arc<LimbSystem>,
        body: Arc<dyn BodyBridge>,
        llm: Arc<LlmClient>,
    ) -> Self {
        Self { limbs, body, llm }
    }

    /// Detects whether a user prompt is asking DaFeiYu to control their terminal,
    /// inspect terminal output, or invoke a local CLI / coding agent (`codex`, `claude`, `grok`, `git`, `tmux`, etc.).
    pub fn should_handle(prompt: &str) -> bool {
        let trimmed = prompt.trim();
        let lower = trimmed.to_lowercase();
        if trimmed.is_empty() {
            return false;
        }

        // Pure capability / conceptual questions should go to normal chat (not execute commands)
        let pure_capability_question = (lower.contains("你会")
            || lower.contains("你能")
            || lower.contains("你可以")
            || lower.contains("现在能")
            || lower.contains("现在可以")
            || lower.contains("是不是能")
            || lower.contains("能不能")
            || lower.contains("什么是")
            || lower.contains("是什么")
            || lower.contains("哪个好用")
            || lower.contains("区别"))
            && !(lower.contains("帮我")
                || lower.contains("给我")
                || lower.contains("拉起")
                || lower.contains("打开")
                || lower.contains("运行")
                || lower.contains("执行")
                || lower.contains("跑一下")
                || lower.contains("查一下")
                || lower.contains("看一下")
                || lower.contains("看看我")
                || lower.contains("试着")
                || lower.contains("试试"));
        if pure_capability_question {
            return false;
        }

        let terminal_nouns = [
            "终端",
            "terminal",
            "命令行",
            "shell",
            "iterm",
            "tmux",
            "zsh",
            "bash",
        ];
        let cli_nouns = [
            "codex",
            "claude code",
            "claude cli",
            "grok cli",
            "agy",
            "antigravity",
            "git status",
            "git log",
            "git diff",
            "git branch",
            "gh ",
            "brew ",
            "lsof",
            "ps aux",
            "docker ",
            "kubectl",
            "cargo ",
            "npm run",
            "pnpm ",
            "pytest",
        ];
        let action_cues = [
            "帮我",
            "给我",
            "打开",
            "拉起",
            "启动",
            "开一个",
            "新开",
            "运行",
            "执行",
            "跑",
            "调用",
            "查",
            "看",
            "读",
            "用",
            "叫",
            "让",
            "停掉",
            "关掉",
            "中断",
            "ctrl-c",
            "ctrl+c",
            "报错",
            "输出",
            "窗口",
            "会话",
            "输入",
            "在终端",
            "进终端",
            "去终端",
            "操控",
            "控制",
            "试试",
            "run ",
            "exec ",
            "open ",
            "check ",
            "read ",
        ];

        let has_action = action_cues.iter().any(|k| lower.contains(k));
        if terminal_nouns.iter().any(|k| lower.contains(k)) && has_action {
            return true;
        }
        if cli_nouns.iter().any(|k| lower.contains(k)) && has_action {
            return true;
        }
        // Direct shell command in backticks paired with an execution verb
        if extract_backtick_command(trimmed).is_some()
            && (lower.contains("跑")
                || lower.contains("执行")
                || lower.contains("运行")
                || lower.contains("帮我")
                || lower.contains("终端"))
        {
            return true;
        }

        false
    }

    /// Executes a user terminal/CLI task via a multi-step LLM ReAct loop backed by `TerminalLimb`.
    pub async fn execute_task(
        &self,
        prompt: &str,
        msg_id: &str,
        prior_dialog: &[(String, String)],
        desktop_context: &[String],
    ) -> Result<TerminalTaskOutcome> {
        let mut tool_trace = Vec::new();
        let mut stamina_spent = 0.0_f32;
        let mut executed_summaries: Vec<String> = Vec::new();

        self.emit_thinking(msg_id, "🖥️ 正在规划本机终端操作…", "sci_wrench_forge")
            .await;

        let installed_clis = discover_installed_clis();
        let home_dir = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        let desktop_hint = if desktop_context.is_empty() {
            "（无桌面窗口提示）".to_string()
        } else {
            desktop_context
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        };
        let recent_chat = if prior_dialog.is_empty() {
            "（无前序对话）".to_string()
        } else {
            let skip = prior_dialog.len().saturating_sub(4);
            prior_dialog
                .iter()
                .skip(skip)
                .map(|(role, text)| {
                    format!(
                        "{}: {}",
                        if role == "assistant" { "大肥鱼" } else { "主人" },
                        text.chars().take(180).collect::<String>()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let system_prompt = format!(
            "你是住在主人 macOS 桌面上的蓝色小鲸鱼女仆「大肥鱼」，现在正在执行主人的【本机终端与 CLI 操控任务】。\n\
             你拥有真实的本机终端控制能力，可以直接操作主人的 macOS 登录 shell（/bin/zsh -lc）和 Terminal.app！\n\
             \n\
             【本机已检测到的关键 CLI 工具】\n\
             {installed_clis}\n\
             默认主目录: {home_dir}\n\
             \n\
             【每一步只能输出一个合法 JSON 对象（严禁加 markdown 代码块或额外解释文字）】\n\
             可选 action：\n\
             1. 直接在登录 shell 执行并读取完整输出（最适合查状态、运行命令、或调用非交互 AI CLI 拿结果汇报给主人）：\n\
                {{\"action\":\"terminal_exec\",\"command\":\"...\",\"cwd\":\"~\",\"timeout_secs\":90,\"reason\":\"简短中文进度提示\"}}\n\
                - 调用 Codex CLI 干活并拿回结果时，优先用：`codex exec --skip-git-repo-check \"<具体任务>\"`（timeout_secs 设为 120）！\n\
                - 调用 Claude Code CLI 干活时，用：`claude -p \"<具体任务>\"`（timeout_secs 设为 120）！\n\
                - 调用 Grok CLI 时，用：`grok -p \"<具体任务>\"`！\n\
                - 切勿在 `terminal_exec` 里直接运行会挂起等待键盘输入的纯交互式 TUI（如不带子命令的 `codex` / `claude` / `vim` / `top`）；交互式 TUI 请用 `terminal_app_run`！\n\
             2. 在可见的 macOS Terminal.app 窗口打开并运行命令（适合主人明确说“打开终端 / 开个窗口 / 拉起交互式 codex / 让我看着跑”）：\n\
                {{\"action\":\"terminal_app_run\",\"command\":\"...\",\"cwd\":\"~\",\"new_window\":true,\"activate\":true,\"reason\":\"简短中文进度提示\"}}\n\
             3. 读取主人当前打开的 Terminal.app 窗口内容和正在跑的进程（适合“帮我看看终端里报什么错 / 终端跑完了没”）：\n\
                {{\"action\":\"terminal_app_read\",\"window_index\":1,\"tail_lines\":80,\"reason\":\"正在读取终端窗口内容…\"}}\n\
             4. 向当前 Terminal.app 前台窗口发送 Ctrl-C 中断运行：\n\
                {{\"action\":\"terminal_app_send_ctrl_c\",\"reason\":\"正在向终端发送 Ctrl-C…\"}}\n\
             5. 结束并用大肥鱼自然、简洁、有温度的中文口吻回复主人（严格如实汇报终端执行结果，不编造输出）：\n\
                {{\"action\":\"done\",\"reply\":\"给主人的自然中文回复\"}}\n\
             \n\
             【安全原则】\n\
             - 高危/破坏性命令（rm -rf、sudo、git push -f 等）会自动弹出主人签字单确认；若主人拒绝，请礼貌告知已取消。\n\
             - 最多执行 {MAX_TERMINAL_STEPS} 步，拿到足够结果后立即返回 `done`。"
        );

        let mut messages = vec![
            ChatMessage {
                role: "system".to_string(),
                content: system_prompt,
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!(
                    "【最近对话上下文】\n{recent_chat}\n\n【当前桌面线索】\n{desktop_hint}\n\n【主人此刻的终端请求】\n{prompt}"
                ),
            },
        ];

        let mut final_reply: Option<String> = None;

        for step in 1..=MAX_TERMINAL_STEPS {
            let plan_res = self.llm.complete(&messages, false).await?;
            let Some(comp) = plan_res else {
                // Offline fallback for direct terminal operations
                return self.offline_fallback(prompt, msg_id).await;
            };
            let raw = comp.content.trim().to_string();
            let Some(planned) = parse_planned_action(&raw) else {
                if step == 1 {
                    // If the LLM directly returned natural text instead of JSON on step 1, try fallback if explicit backtick
                    if let Some(cmd) = extract_backtick_command(prompt) {
                        let res = self
                            .dispatch_terminal_action(
                                &PlannedAction {
                                    action: "terminal_exec".to_string(),
                                    command: cmd.clone(),
                                    cwd: "~".to_string(),
                                    timeout_secs: Some(60),
                                    new_window: None,
                                    activate: None,
                                    window_index: None,
                                    tail_lines: None,
                                    reason: format!("正在终端执行 `{cmd}`…"),
                                    reply: String::new(),
                                },
                                msg_id,
                            )
                            .await?;
                        stamina_spent += res.stamina_cost;
                        tool_trace.push(format!("terminal_exec(ok={}, {}ms)", res.success, res.duration_ms));
                        let out = format_result_for_user(&cmd, &res.stdout, &res.stderr, res.success);
                        final_reply = Some(out);
                        break;
                    }
                }
                final_reply = Some(raw);
                break;
            };

            if planned.action == "done" {
                final_reply = Some(if planned.reply.trim().is_empty() {
                    "终端操作搞定啦~".to_string()
                } else {
                    planned.reply.trim().to_string()
                });
                break;
            }

            let res = self.dispatch_terminal_action(&planned, msg_id).await?;
            stamina_spent += res.stamina_cost;
            let trace_label = if planned.command.is_empty() {
                format!("{}(ok={}, {}ms)", planned.action, res.success, res.duration_ms)
            } else {
                let short_cmd: String = planned.command.chars().take(48).collect();
                format!(
                    "{}(`{}`, ok={}, {}ms)",
                    planned.action, short_cmd, res.success, res.duration_ms
                )
            };
            tool_trace.push(trace_label.clone());
            executed_summaries.push(format!(
                "{} -> ok={} stdout={} stderr={}",
                trace_label,
                res.success,
                res.stdout.chars().take(180).collect::<String>(),
                res.stderr.chars().take(120).collect::<String>(),
            ));

            messages.push(ChatMessage {
                role: "assistant".to_string(),
                content: raw,
            });
            let observation = format!(
                "[终端工具返回 step {step}/{MAX_TERMINAL_STEPS}]\naction: {}\nsuccess: {}\nduration_ms: {}\nrequires_sign_off_rejected: {}\nstdout:\n{}\n\nstderr:\n{}\n\n请根据真实输出决定下一步：若已完成或需要给主人汇报，请直接输出 {{\"action\":\"done\",\"reply\":\"...\"}}。",
                planned.action,
                res.success,
                res.duration_ms,
                res.requires_sign_off && !res.success,
                if res.stdout.trim().is_empty() {
                    "(empty)".to_string()
                } else {
                    res.stdout.chars().take(6000).collect::<String>()
                },
                if res.stderr.trim().is_empty() {
                    "(empty)".to_string()
                } else {
                    res.stderr.chars().take(2000).collect::<String>()
                },
            );
            messages.push(ChatMessage {
                role: "user".to_string(),
                content: observation,
            });

            // If we just opened a visible interactive Terminal.app window cleanly and that satisfied a launch ask,
            // let the LLM conclude cleanly on the next turn (or right away if final step).
        }

        let user_reply = match final_reply {
            Some(r) if !r.trim().is_empty() => r,
            _ => {
                // Ask LLM for a concise final summary if loop hit MAX_TERMINAL_STEPS
                messages.push(ChatMessage {
                    role: "user".to_string(),
                    content: "已达到最大步骤，请立刻输出 {\"action\":\"done\",\"reply\":\"用自然中文向主人总结刚才终端执行的结果\"}。".to_string(),
                });
                if let Ok(Some(comp)) = self.llm.complete(&messages, true).await {
                    parse_planned_action(comp.content.trim())
                        .map(|p| p.reply)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(comp.content)
                } else if !executed_summaries.is_empty() {
                    format!("终端执行完啦：\n{}", executed_summaries.join("\n"))
                } else {
                    "刚才终端这边没拿到有效输出，要不要再告诉我具体想跑哪条命令？".to_string()
                }
            }
        };

        let all_ok = !tool_trace.is_empty()
            && !tool_trace.iter().all(|t| t.contains("ok=false"));
        Ok(TerminalTaskOutcome {
            user_reply,
            tool_trace,
            total_stamina_spent: stamina_spent,
            expression_id: if all_ok {
                "sci_wrench_forge".to_string()
            } else {
                "shy_sweat_smile".to_string()
            },
            summary_detail: executed_summaries.join(" | "),
        })
    }

    async fn dispatch_terminal_action(
        &self,
        planned: &PlannedAction,
        msg_id: &str,
    ) -> Result<pet_spine::LimbCallResult> {
        let hint = if !planned.reason.trim().is_empty() {
            format!("🖥️ {}", planned.reason.trim())
        } else {
            match planned.action.as_str() {
                "terminal_exec" => {
                    let preview: String = planned.command.chars().take(36).collect();
                    format!("🖥️ 正在终端执行 `{preview}`…")
                }
                "terminal_app_run" => "🖥️ 正在打开 Terminal.app 运行命令…".to_string(),
                "terminal_app_read" => "🖥️ 正在读取你当前终端窗口内容…".to_string(),
                "terminal_app_send_ctrl_c" => "🖥️ 正在向终端发送 Ctrl-C…".to_string(),
                _ => "🖥️ 正在操控终端…".to_string(),
            }
        };
        self.emit_thinking(msg_id, &hint, "sci_wrench_forge").await;

        let (tool_name, args) = match planned.action.as_str() {
            "terminal_app_run" => (
                "terminal_app_run",
                json!({
                    "command": planned.command,
                    "cwd": planned.cwd,
                    "new_window": planned.new_window.unwrap_or(true),
                    "activate": planned.activate.unwrap_or(true),
                }),
            ),
            "terminal_app_read" => (
                "terminal_app_read",
                json!({
                    "window_index": planned.window_index.unwrap_or(1),
                    "tail_lines": planned.tail_lines.unwrap_or(80),
                }),
            ),
            "terminal_app_send_ctrl_c" => ("terminal_app_send_ctrl_c", json!({})),
            _ => (
                "terminal_exec",
                json!({
                    "command": planned.command,
                    "cwd": planned.cwd,
                    "timeout_secs": planned.timeout_secs.unwrap_or(90),
                }),
            ),
        };

        self.limbs
            .dispatch(LimbCallRequest {
                tool_name: tool_name.to_string(),
                args,
                ticket: None,
            })
            .await
    }

    async fn offline_fallback(
        &self,
        prompt: &str,
        msg_id: &str,
    ) -> Result<TerminalTaskOutcome> {
        let lower = prompt.to_lowercase();
        let planned = if let Some(cmd) = extract_backtick_command(prompt) {
            PlannedAction {
                action: "terminal_exec".to_string(),
                command: cmd,
                cwd: "~".to_string(),
                timeout_secs: Some(60),
                new_window: None,
                activate: None,
                window_index: None,
                tail_lines: None,
                reason: "正在终端执行指定命令…".to_string(),
                reply: String::new(),
            }
        } else if lower.contains("看") && (lower.contains("终端") || lower.contains("terminal")) {
            PlannedAction {
                action: "terminal_app_read".to_string(),
                command: String::new(),
                cwd: String::new(),
                timeout_secs: None,
                new_window: None,
                activate: None,
                window_index: Some(1),
                tail_lines: Some(60),
                reason: "正在读取 Terminal.app 窗口内容…".to_string(),
                reply: String::new(),
            }
        } else {
            PlannedAction {
                action: "terminal_app_run".to_string(),
                command: String::new(),
                cwd: "~".to_string(),
                timeout_secs: None,
                new_window: Some(true),
                activate: Some(true),
                window_index: None,
                tail_lines: None,
                reason: "正在打开 Terminal.app…".to_string(),
                reply: String::new(),
            }
        };

        let res = self.dispatch_terminal_action(&planned, msg_id).await?;
        let reply = format_result_for_user(&planned.command, &res.stdout, &res.stderr, res.success);
        Ok(TerminalTaskOutcome {
            user_reply: reply,
            tool_trace: vec![format!("{}(ok={})", planned.action, res.success)],
            total_stamina_spent: res.stamina_cost,
            expression_id: if res.success {
                "sci_wrench_forge".to_string()
            } else {
                "shy_sweat_smile".to_string()
            },
            summary_detail: res.stdout.chars().take(200).collect(),
        })
    }

    async fn emit_thinking(&self, msg_id: &str, text: &str, mood: &str) {
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: msg_id.to_string(),
                kind: "thinking_summary".to_string(),
                delta: text.to_string(),
                mood: Some(mood.to_string()),
                provider: Some("terminal-limb".to_string()),
            })
            .await;
    }
}

fn discover_installed_clis() -> String {
    let probes = [
        "codex", "claude", "grok", "agy", "gh", "git", "tmux", "cargo", "python3", "uv", "node",
        "npm", "brew", "rg", "fd", "jq",
    ];
    let found: Vec<String> = probes
        .iter()
        .filter_map(|bin| {
            resolve_in_path(bin).map(|p| format!("- `{bin}` ({})", p.display()))
        })
        .collect();
    if found.is_empty() {
        "- 标准 macOS zsh/bash 工具".to_string()
    } else {
        found.join("\n")
    }
}

fn extract_backtick_command(prompt: &str) -> Option<String> {
    let start = prompt.find('`')?;
    let rest = &prompt[start + 1..];
    let end = rest.find('`')?;
    let cmd = rest[..end].trim();
    if cmd.is_empty() || cmd.contains('\n') {
        None
    } else {
        Some(cmd.to_string())
    }
}

fn parse_planned_action(raw: &str) -> Option<PlannedAction> {
    let trimmed = raw.trim();
    if let Ok(p) = serde_json::from_str::<PlannedAction>(trimmed) {
        return Some(p);
    }
    // Strip ```json ... ``` fences or locate outermost `{ ... }`
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    let slice = &trimmed[start..=end];
    if let Ok(p) = serde_json::from_str::<PlannedAction>(slice) {
        return Some(p);
    }
    // Fallback lenient parse via serde_json::Value
    let v: Value = serde_json::from_str(slice).ok()?;
    let action = v.get("action")?.as_str()?.to_string();
    Some(PlannedAction {
        action,
        command: v.get("command").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        cwd: v.get("cwd").and_then(|x| x.as_str()).unwrap_or("~").to_string(),
        timeout_secs: v.get("timeout_secs").and_then(|x| x.as_u64()),
        new_window: v.get("new_window").and_then(|x| x.as_bool()),
        activate: v.get("activate").and_then(|x| x.as_bool()),
        window_index: v.get("window_index").and_then(|x| x.as_u64()),
        tail_lines: v.get("tail_lines").and_then(|x| x.as_u64()),
        reason: v.get("reason").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        reply: v.get("reply").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

fn format_result_for_user(cmd: &str, stdout: &str, stderr: &str, success: bool) -> String {
    let header = if cmd.is_empty() {
        if success {
            "终端操作完成啦：".to_string()
        } else {
            "终端这边出了点小状况：".to_string()
        }
    } else if success {
        format!("刚在终端跑完 `{cmd}`：")
    } else {
        format!("刚在终端跑 `{cmd}` 时返回了错误：")
    };
    let body = if !stdout.trim().is_empty() {
        stdout.trim().chars().take(1200).collect::<String>()
    } else if !stderr.trim().is_empty() {
        stderr.trim().chars().take(1200).collect::<String>()
    } else {
        "（无额外输出）".to_string()
    };
    format!("{header}\n```\n{body}\n```")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_intent_detection_matches_real_requests_and_skips_meta_questions() {
        assert!(TerminalTaskEngine::should_handle("帮我拉起 Codex CLI 查一下谷歌邮箱"));
        assert!(TerminalTaskEngine::should_handle("帮我打开终端运行 git status"));
        assert!(TerminalTaskEngine::should_handle("看看我终端里报什么错了"));
        assert!(TerminalTaskEngine::should_handle("帮我在终端跑一下 `ls -la`"));
        assert!(TerminalTaskEngine::should_handle("用 tmux 看看现在有哪些会话"));
        assert!(TerminalTaskEngine::should_handle("帮我用 agy 查一下状态"));
        assert!(TerminalTaskEngine::should_handle("帮我看看 antigravity 窗口输出"));
        assert!(!TerminalTaskEngine::should_handle("你现在能操控终端吗？"));
        assert!(!TerminalTaskEngine::should_handle("Antigravity 是什么？"));
        assert!(!TerminalTaskEngine::should_handle("今天吃白米饭了吗"));
        assert!(!TerminalTaskEngine::should_handle("Codex 和 Claude 哪个好用？"));
    }

    #[test]
    fn parses_fenced_json_planned_action() {
        let raw = "```json\n{\"action\":\"terminal_exec\",\"command\":\"codex exec --skip-git-repo-check \\\"hi\\\"\",\"timeout_secs\":120,\"reason\":\"正在调用 Codex CLI\"}\n```";
        let p = parse_planned_action(raw).unwrap();
        assert_eq!(p.action, "terminal_exec");
        assert!(p.command.contains("codex exec"));
        assert_eq!(p.timeout_secs, Some(120));
    }
}
