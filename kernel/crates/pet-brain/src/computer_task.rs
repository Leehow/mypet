//! Adaptive Computer-Use & Metacognitive `CUA → Seatbelt Sandbox Script` Pivot Engine.
//!
//! Philosophy:
//! 1. **Biological Cost Ladder**: Before touching fragile, high-ATP GUI clicking (`DesktopCuaLimb`, 5.0 ATP/step),
//!    DaFeiYu evaluates whether the task is faster, cleaner, and more reliable as a **Seatbelt Sandbox Script**
//!    (`DreamForge`, 1.0~2.0 ATP, later upgradable to a stripped native Rust binary during REM sleep!).
//! 2. **Real Multi-Step CUA with Live Friction Self-Discovery**:
//!    When GUI interaction IS requested or required (e.g., opening TextEdit to compose a visible note,
//!    trying Calculator buttons under stress test, inspecting desktop UI elements), she dispatches real
//!    `DesktopCuaLimb` actions (Ghost Claw + 350ms Human Yield + Sign-Off Slip).
//! 3. **Automatic Self-Discovery Pivot (`CUA → Sandbox Script`)**:
//!    If CUA hits real friction — macOS Accessibility denied (`-1719`), UI element missing, awkward
//!    multi-click repetition, or excessive stamina burn — DaFeiYu **self-discovers the inefficiency**,
//!    records a `cua_lesson` in long-term semantic memory + publishes a `PainSignal`, **aborts clumsy CUA**,
//!    writes a Python script inside her macOS Seatbelt Workbench sandbox, executes it with read-only
//!    scoped `CapabilityTicket`, inspects the verified stdout result, and reports back honestly!

use crate::llm::{ChatMessage, LlmClient};
use anyhow::Result;
use pet_limbs::LimbSystem;
use pet_memory::MemoryStore;
use pet_spine::{
    BodyBridge, CapabilityTicket, KernelMessage, LimbCallRequest, ModulatorSnapshot, NeuralBus,
    OrganismEvent, PainKind,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionRoute {
    /// Proactively skipped CUA and ran directly in Seatbelt Sandbox Script (cleaner & cheaper!)
    DirectSandboxScript,
    /// Completed cleanly using Desktop CUA (e.g. TextEdit live document or AX click)
    DesktopCuaSucceeded,
    /// Started with Desktop CUA, self-discovered friction/awkwardness, and auto-pivoted to Seatbelt Sandbox Script!
    CuaPivotedToSandboxScript,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ComputerTaskOutcome {
    pub route: ExecutionRoute,
    pub cua_attempts: Vec<String>,
    pub friction_discovered: Option<String>,
    pub script_tool_name: Option<String>,
    pub script_stdout: Option<String>,
    pub verified_success: bool,
    pub total_stamina_spent: f32,
    pub expression_id: String,
    pub tool_trace: Vec<String>,
    pub user_reply: String,
}

pub struct ComputerTaskEngine {
    memory: MemoryStore,
    limbs: Arc<LimbSystem>,
    body: Arc<dyn BodyBridge>,
    bus: NeuralBus,
    llm: Arc<LlmClient>,
}

impl ComputerTaskEngine {
    pub fn new(
        memory: MemoryStore,
        limbs: Arc<LimbSystem>,
        body: Arc<dyn BodyBridge>,
        bus: NeuralBus,
        llm: Arc<LlmClient>,
    ) -> Self {
        Self {
            memory,
            limbs,
            body,
            bus,
            llm,
        }
    }

    /// Detects whether a user prompt is asking DaFeiYu to execute an actual computer / CUA / sandbox-script task.
    pub fn should_handle_as_computer_task(prompt: &str) -> bool {
        let l = prompt.to_lowercase();
        let wants_ppt_edit = (l.contains("ppt") || l.contains("powerpoint") || l.contains("幻灯片"))
            && (l.contains("写上")
                || l.contains("写进")
                || l.contains("加上")
                || l.contains("加一页")
                || l.contains("加到")
                || l.contains("插入")
                || l.contains("写入")
                || l.contains("添加"))
            && !l.contains("你会用");
        let explicit_cua = has_explicit_cua_intent(&l)
            || wants_ppt_edit
            || l.contains("计算器")
            || l.contains("文本编辑")
            || l.contains("textedit")
            || l.contains("点按钮")
            || l.contains("帮我点")
            || l.contains("操作桌面")
            || l.contains("操作一下")
            || l.contains("建个文档")
            || l.contains("新建文档")
            || l.contains("新建一个文档");
        let explicit_script_task = (l.contains("沙盒") || l.contains("写个脚本") || l.contains("写脚本") || l.contains("跑个脚本") || l.contains("跑脚本"))
            && (l.contains("帮我") || l.contains("统计") || l.contains("算") || l.contains("查") || l.contains("分析") || l.contains("测试"));
        let heavy_local_compute = (l.contains("帮我统计") || l.contains("帮我算") || l.contains("统计一下") || l.contains("批量分析") || l.contains("排个") || l.contains("top "))
            && (l.contains("pdf") || l.contains("papers") || l.contains("论文") || l.contains("文件") || l.contains("大小") || l.contains("×") || l.contains("*") || l.contains("代码") || l.contains("目录"));
        explicit_cua || explicit_script_task || heavy_local_compute
    }

    /// Runs a computer task through the Biological Cost Ladder + CUA Friction Self-Discovery + Seatbelt Sandbox Pivot!
    pub async fn execute_task(
        &self,
        prompt: &str,
        msg_id: &str,
        snap: &ModulatorSnapshot,
        extra_ticket: Option<CapabilityTicket>,
    ) -> Result<ComputerTaskOutcome> {
        let lower = prompt.to_lowercase();
        let wants_textedit = lower.contains("textedit")
            || lower.contains("文本编辑")
            || lower.contains("建个文档")
            || lower.contains("新建文档")
            || lower.contains("新建一个文档");
        let wants_ppt_edit = (lower.contains("ppt") || lower.contains("powerpoint") || lower.contains("幻灯片"))
            && (lower.contains("写上")
                || lower.contains("写进")
                || lower.contains("加上")
                || lower.contains("加一页")
                || lower.contains("加到")
                || lower.contains("插入")
                || lower.contains("写入")
                || lower.contains("添加"));
        let wants_calculator = lower.contains("计算器") || lower.contains("calculator");
        let explicit_cua = has_explicit_cua_intent(&lower)
            || wants_textedit
            || wants_ppt_edit
            || wants_calculator
            || lower.contains("点按钮")
            || lower.contains("帮我点")
            || lower.contains("操作桌面");
        let script_clearly_better = is_script_clearly_better(&lower);

        let mut trace = Vec::new();
        let mut cua_attempts = Vec::new();
        let mut stamina_spent = 0.0_f32;

        // 1. Check past CUA friction lessons in memory so she gets smarter over time!
        let past_cua_lessons = self
            .memory
            .search_semantic_facts("CUA 沙盒脚本", 3)
            .unwrap_or_default();
        let learned_ax_friction = past_cua_lessons.iter().any(|f| {
            f.category == "cua_lesson"
                && (f.content.contains("ax_permission_denied")
                    || f.content.contains("-1719")
                    || f.content.contains("辅助功能")
                    || f.content.contains("弹窗等待超时"))
        });

        // 2. Cost-Ladder Decision:
        //    - If task is clearly data/batch/math/file-stats AND user didn't explicitly demand GUI CUA (or stamina is low),
        //      PROACTIVELY skip CUA and go straight to Seatbelt Sandbox Script!
        if (!explicit_cua && script_clearly_better)
            || (!wants_textedit && !wants_ppt_edit && script_clearly_better && (snap.stamina < 30.0 || (learned_ax_friction && !wants_calculator)))
        {
            let why = if learned_ax_friction {
                "我记得之前用 CUA 点界面踩过辅助权限/繁琐坑，这类任务直接进沙盒写脚本一步到位更快更省体力！"
            } else {
                "💡 这个任务如果用 CUA 一步步点界面太慢还容易点歪，我直接去 Seatbelt 沙盒写个脚本跑完看结果！"
            };
            self.emit_thinking(msg_id, why, "sci_wrench_forge").await;
            trace.push("cost_ladder:direct_sandbox_script".to_string());

            let (tool_name, stdout, ok, cost) = self
                .run_sandbox_script_task(prompt, msg_id, extra_ticket)
                .await?;
            stamina_spent += cost;
            trace.push(format!("dream_forge:{tool_name}"));

            let reply = self
                .compose_task_report(
                    prompt,
                    &ExecutionRoute::DirectSandboxScript,
                    &cua_attempts,
                    None,
                    Some(&tool_name),
                    &stdout,
                    ok,
                )
                .await;

            return Ok(ComputerTaskOutcome {
                route: ExecutionRoute::DirectSandboxScript,
                cua_attempts,
                friction_discovered: None,
                script_tool_name: Some(tool_name),
                script_stdout: Some(stdout),
                verified_success: ok,
                total_stamina_spent: stamina_spent,
                expression_id: if ok {
                    "sci_wrench_forge".to_string()
                } else {
                    "shy_sweat_smile".to_string()
                },
                tool_trace: trace,
                user_reply: reply,
            });
        }

        // 3. Real Desktop CUA Attempt (with Ghost Claw + Human Yield + Live Friction Self-Monitoring!)
        self.emit_thinking(
            msg_id,
            "🐾 伸出幽灵小爪尝试 Desktop CUA 操控桌面（同时监测是不是太卡手）…",
            "play_gamepad",
        )
        .await;

        let discovered_friction: Option<String>;

        if wants_ppt_edit {
            // Semantic PowerPoint CUA: inspect active presentation first (~240ms), draft context-aware text,
            // and append a clean non-destructive text box to the last slide (unsaved so user can Cmd+Z / Cmd+S)!
            let insp = self
                .limbs
                .dispatch(LimbCallRequest {
                    tool_name: "cua_powerpoint_inspect".to_string(),
                    args: serde_json::json!({}),
                    ticket: None,
                })
                .await?;
            stamina_spent += insp.stamina_cost;
            trace.push(format!("cua_powerpoint_inspect(ok={})", insp.success));
            if !insp.success {
                let reason = summarize_friction(&insp.stderr);
                cua_attempts.push(format!("❌ PowerPoint 读取失败：{reason}"));
                discovered_friction = Some(reason);
            } else {
                let slide_text = self.draft_powerpoint_addition(prompt, &insp.stdout).await;
                let new_slide = lower.contains("加一页") || lower.contains("新建一页") || lower.contains("新增一页");
                let edit_res = self
                    .limbs
                    .dispatch(LimbCallRequest {
                        tool_name: "cua_powerpoint_append_last_slide".to_string(),
                        args: serde_json::json!({
                            "app": "Microsoft PowerPoint",
                            "text": slide_text,
                            "new_slide": new_slide,
                            "x": 920.0,
                            "y": 460.0,
                            "label": "写入 PowerPoint 最后一页"
                        }),
                        ticket: None,
                    })
                    .await?;
                stamina_spent += edit_res.stamina_cost;
                trace.push(format!("cua_powerpoint_append_last_slide(ok={})", edit_res.success));
                if edit_res.success {
                    let combined_out = format!(
                        "PowerPoint 检查: {}\n写入结果: {}\n写入正文:\n{}",
                        insp.stdout, edit_res.stdout, slide_text
                    );
                    cua_attempts.push(format!("✅ PowerPoint 语义写入成功：{}", edit_res.stdout));
                    let reply = self
                        .compose_task_report(
                            prompt,
                            &ExecutionRoute::DesktopCuaSucceeded,
                            &cua_attempts,
                            None,
                            None,
                            &combined_out,
                            true,
                        )
                        .await;
                    return Ok(ComputerTaskOutcome {
                        route: ExecutionRoute::DesktopCuaSucceeded,
                        cua_attempts,
                        friction_discovered: None,
                        script_tool_name: None,
                        script_stdout: Some(combined_out),
                        verified_success: true,
                        total_stamina_spent: stamina_spent,
                        expression_id: "joy_thumbsup".to_string(),
                        tool_trace: trace,
                        user_reply: reply,
                    });
                } else {
                    let reason = summarize_friction(&edit_res.stderr);
                    cua_attempts.push(format!("❌ PowerPoint 写入受阻：{reason}"));
                    discovered_friction = Some(reason);
                }
            }
        } else if wants_textedit {
            // Semantic GUI Automation in macOS TextEdit: author clean structured content and create a real live document window!
            let doc_body = self.draft_textedit_document_content(prompt).await;
            let req = LimbCallRequest {
                tool_name: "cua_textedit_compose".to_string(),
                args: serde_json::json!({
                    "app": "TextEdit",
                    "text": doc_body,
                    "x": 520.0,
                    "y": 300.0,
                    "label": "在 TextEdit 创建可视化文档"
                }),
                ticket: None,
            };
            let res = self.limbs.dispatch(req).await?;
            stamina_spent += res.stamina_cost;
            trace.push(format!("cua_textedit_compose(ok={})", res.success));
            if res.success {
                cua_attempts.push(format!("✅ TextEdit GUI 语义创建成功：{}", res.stdout));
                let reply = self
                    .compose_task_report(
                        prompt,
                        &ExecutionRoute::DesktopCuaSucceeded,
                        &cua_attempts,
                        None,
                        None,
                        &res.stdout,
                        true,
                    )
                    .await;
                return Ok(ComputerTaskOutcome {
                    route: ExecutionRoute::DesktopCuaSucceeded,
                    cua_attempts,
                    friction_discovered: None,
                    script_tool_name: None,
                    script_stdout: Some(res.stdout),
                    verified_success: true,
                    total_stamina_spent: stamina_spent,
                    expression_id: "joy_thumbsup".to_string(),
                    tool_trace: trace,
                    user_reply: reply,
                });
            } else {
                let reason = format!("TextEdit CUA 受阻: {}", res.stderr);
                cua_attempts.push(format!("❌ {reason}"));
                discovered_friction = Some(reason);
            }
        } else {
            // General / Pressure-Test GUI CUA sequence:
            // Step A: Inspect live desktop UI tree via `cua_inspect_desktop`
            let target_app = if wants_calculator {
                "Calculator"
            } else if lower.contains("finder") || lower.contains("访达") {
                "Finder"
            } else {
                ""
            };
            if !target_app.is_empty() && wants_calculator {
                let open_res = self
                    .limbs
                    .dispatch(LimbCallRequest {
                        tool_name: "cua_open_app".to_string(),
                        args: serde_json::json!({
                            "app": target_app,
                            "x": 620.0,
                            "y": 340.0,
                            "label": format!("启动 {target_app}")
                        }),
                        ticket: None,
                    })
                    .await?;
                stamina_spent += open_res.stamina_cost;
                trace.push(format!("cua_open_app({target_app}, ok={})", open_res.success));
                cua_attempts.push(if open_res.success {
                    format!("✅ 已通过 CUA 打开 `{target_app}`")
                } else {
                    format!("❌ 打开 `{target_app}` 失败：{}", open_res.stderr)
                });
            }

            let insp = self
                .limbs
                .dispatch(LimbCallRequest {
                    tool_name: "cua_inspect_desktop".to_string(),
                    args: serde_json::json!({ "app": target_app }),
                    ticket: None,
                })
                .await?;
            stamina_spent += insp.stamina_cost;
            trace.push(format!("cua_inspect_desktop(ok={})", insp.success));

            if !insp.success {
                let reason = summarize_friction(&insp.stderr);
                cua_attempts.push(format!("⚠️ CUA 探查 UI 控件遇阻：{reason}"));
                discovered_friction = Some(reason);
            } else if wants_calculator {
                // Even if AX is granted, clicking 15-20 individual Calculator buttons costs huge ATP & is clumsy!
                // Try one click to test live friction, or self-discover excessive click repetition!
                let click_res = self
                    .limbs
                    .dispatch(LimbCallRequest {
                        tool_name: "cua_click_button".to_string(),
                        args: serde_json::json!({
                            "app": "Calculator",
                            "button": "1",
                            "x": 600.0,
                            "y": 360.0,
                            "label": "尝试点击计算器按钮"
                        }),
                        ticket: None,
                    })
                    .await?;
                stamina_spent += click_res.stamina_cost;
                trace.push(format!("cua_click_button(Calculator, ok={})", click_res.success));
                if !click_res.success {
                    let reason = summarize_friction(&click_res.stderr);
                    cua_attempts.push(format!("⚠️ 点击计算器按钮失败：{reason}"));
                    discovered_friction = Some(reason);
                } else {
                    let reason = "计算器逐个按按钮太慢太耗体力（每步 5 ATP 且易点错），明显用沙盒脚本算一步出精确结果更顺手！".to_string();
                    cua_attempts.push("✅ 试点了第一个按钮，但发现多位数计算靠点按钮太笨重".to_string());
                    discovered_friction = Some(reason);
                }
            } else {
                // For complex/batch tasks attempted via CUA, self-discover whether script is cleaner!
                if script_clearly_better {
                    let reason = "探查完窗口后发现这个任务涉及批量文件/统计计算，靠 CUA 点界面要十几步太别扭，不如直接进沙盒写脚本一键跑完再看结果！".to_string();
                    cua_attempts.push(format!("✅ CUA 探查完成：{}", insp.stdout.chars().take(120).collect::<String>()));
                    discovered_friction = Some(reason);
                } else {
                    // Pure desktop inspection succeeded cleanly!
                    cua_attempts.push(format!("✅ CUA 成功读取桌面状态与 UI 树：{}", insp.stdout));
                    let reply = self
                        .compose_task_report(
                            prompt,
                            &ExecutionRoute::DesktopCuaSucceeded,
                            &cua_attempts,
                            None,
                            None,
                            &insp.stdout,
                            true,
                        )
                        .await;
                    return Ok(ComputerTaskOutcome {
                        route: ExecutionRoute::DesktopCuaSucceeded,
                        cua_attempts,
                        friction_discovered: None,
                        script_tool_name: None,
                        script_stdout: Some(insp.stdout),
                        verified_success: true,
                        total_stamina_spent: stamina_spent,
                        expression_id: "cur_magnify".to_string(),
                        tool_trace: trace,
                        user_reply: reply,
                    });
                }
            }
        }

        // 4. SELF-DISCOVERY PIVOT: CUA felt clumsy / blocked -> Abort CUA, record metacognitive lesson,
        //    write & execute a clean script inside macOS Seatbelt Workbench sandbox, and inspect the verified result!
        let friction_msg = discovered_friction
            .unwrap_or_else(|| "CUA 桌面点击步骤繁琐且耗时，改用沙盒脚本更稳妥".to_string());

        self.record_cua_friction_lesson(prompt, &friction_msg);
        self.emit_thinking(
            msg_id,
            &format!("💡 发现 CUA 不顺手（{}）→ 自动改去 Seatbelt 沙盒写脚本跑完再看结果！", friction_msg.chars().take(36).collect::<String>()),
            "sci_wrench_forge",
        )
        .await;
        trace.push("self_discovery:pivot_cua_to_sandbox_script".to_string());

        let (tool_name, stdout, ok, cost) = self
            .run_sandbox_script_task(prompt, msg_id, extra_ticket)
            .await?;
        stamina_spent += cost;
        trace.push(format!("dream_forge:{tool_name}"));

        let reply = self
            .compose_task_report(
                prompt,
                &ExecutionRoute::CuaPivotedToSandboxScript,
                &cua_attempts,
                Some(&friction_msg),
                Some(&tool_name),
                &stdout,
                ok,
            )
            .await;

        Ok(ComputerTaskOutcome {
            route: ExecutionRoute::CuaPivotedToSandboxScript,
            cua_attempts,
            friction_discovered: Some(friction_msg),
            script_tool_name: Some(tool_name),
            script_stdout: Some(stdout),
            verified_success: ok,
            total_stamina_spent: stamina_spent,
            expression_id: if ok {
                "cur_lightbulb".to_string()
            } else {
                "shy_sweat_smile".to_string()
            },
            tool_trace: trace,
            user_reply: reply,
        })
    }

    /// Authors, runs (inside macOS Seatbelt Workbench with scoped read-only CapabilityTicket),
    /// and auto-repairs once if needed a Python 3 script solving `prompt`!
    async fn run_sandbox_script_task(
        &self,
        prompt: &str,
        msg_id: &str,
        extra_ticket: Option<CapabilityTicket>,
    ) -> Result<(String, String, bool, f32)> {
        let granted_paths = resolve_safe_read_paths_from_prompt(prompt, extra_ticket.as_ref());
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        let ticket = CapabilityTicket {
            ticket_id: Uuid::new_v4().to_string(),
            granted_paths: granted_paths.clone(),
            read_only: true,
            allow_network: false,
            expires_at_unix: now + 120,
        };

        let tool_name = choose_sandbox_tool_name(prompt);
        let code = self
            .author_task_python_script(prompt, &granted_paths, None)
            .await;
        let desc = format!(
            "大肥鱼为任务「{}」在 Seatbelt 沙盒里编写的只读执行脚本",
            prompt.chars().take(28).collect::<String>()
        );
        self.limbs.forge.register_draft_script(
            &tool_name,
            &desc,
            "python",
            &code,
            r#"{"type":"object","properties":{"prompt":{"type":"string"},"paths":{"type":"array"}}}"#,
        )?;

        let path_strings: Vec<String> = granted_paths
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        let input_args = serde_json::json!({
            "prompt": prompt,
            "paths": path_strings,
        });

        let mut res = self
            .limbs
            .forge
            .run_tool(&tool_name, &input_args, Some(ticket.clone()))
            .await?;

        // One-shot self-repair inside Seatbelt if script threw an exception or printed nothing!
        if !res.success || res.stdout.trim().is_empty() {
            let err_hint = if !res.stderr.trim().is_empty() {
                res.stderr.chars().take(360).collect::<String>()
            } else {
                "Script produced empty stdout".to_string()
            };
            self.emit_thinking(
                msg_id,
                "🔧 沙盒脚本第一次跑出了点小错，正在自动修 Bug 重跑…",
                "sci_code_laptop",
            )
            .await;
            let repaired = self
                .author_task_python_script(prompt, &granted_paths, Some(&err_hint))
                .await;
            let _ = self.limbs.forge.register_draft_script(
                &tool_name,
                &format!("{desc} (自修复版)"),
                "python",
                &repaired,
                r#"{"type":"object","properties":{"prompt":{"type":"string"},"paths":{"type":"array"}}}"#,
            );
            res = self
                .limbs
                .forge
                .run_tool(&tool_name, &input_args, Some(ticket))
                .await?;
        }

        let stdout = if !res.stdout.trim().is_empty() {
            res.stdout.trim().chars().take(1600).collect()
        } else {
            res.stderr.trim().chars().take(600).collect()
        };
        Ok((tool_name, stdout, res.success, res.stamina_cost.min(2.0)))
    }

    async fn author_task_python_script(
        &self,
        prompt: &str,
        granted_paths: &[PathBuf],
        repair_err: Option<&str>,
    ) -> String {
        let paths_str: Vec<String> = granted_paths
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        let repair_hint = match repair_err {
            Some(e) => format!("\nPrevious run failed inside macOS Seatbelt sandbox with:\n{e}\nFix cleanly."),
            None => String::new(),
        };
        let sys = format!(
            "You are Cyber-Pet DaFeiYu's Seatbelt Sandbox Script Author. Write ONLY raw Python 3 stdlib source code (NO markdown fences, NO explanation) to solve the host's task cleanly and print a concise, factual human-readable summary or JSON to stdout.\n\
             Strict sandbox contract:\n\
             1. Read optional JSON args from `sys.argv[1]` (or env `PET_INPUT_JSON`), containing `{{\"prompt\": ..., \"paths\": [...]}}`.\n\
             2. Granted read-only paths on this Mac: {paths_str:?}.\n\
             3. Strictly READ-ONLY (never write outside PET_OUT_DIR, never access network, never touch ~/.ssh or Keychains, never spawn external network tools).\n\
             4. Compute REAL exact numbers/results from actual math or actual files in granted paths; NEVER fabricate numbers.\n\
             5. Print the verified result cleanly to stdout and exit 0.{repair_hint}"
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!("Host task: {prompt}"),
            },
        ];

        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let code = strip_code_fences(&comp.content);
            if code.contains("print") && code.lines().count() >= 3 && !code.contains("rm -rf") {
                return code;
            }
        }

        // Deterministic offline fallback script (handles math expressions & directory PDF/file statistics!)
        offline_sandbox_fallback_script(prompt)
    }

    async fn draft_textedit_document_content(&self, prompt: &str) -> String {
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: "你正在帮主人在 macOS 文本编辑 (TextEdit) 里新建一份简洁清晰的文档。直接输出文档正文内容（不要寒暄、不要解释、不要包代码块），控制在 120~260 字。".to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: prompt.to_string(),
            },
        ];
        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let clean = comp.content.trim();
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
        format!(
            "【大肥鱼 CUA 桌面协作笔记】\n时间：{}\n需求：{}\n\n- [ ] 核对今日核心实验/开发目标\n- [ ] 休息喝水，别连续久坐哦 🐳",
            chrono::Local::now().format("%Y-%m-%d %H:%M"),
            prompt.chars().take(60).collect::<String>()
        )
    }

    async fn draft_powerpoint_addition(&self, prompt: &str, ppt_json: &str) -> String {
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: "请根据用户要求和当前 PowerPoint 课件信息，输出要直接写入幻灯片文本框的简洁纯文本（不要 Markdown 代码块、不要多余寒暄）。若用户已给出具体文案就原样整理；若用户只说写「课后作业/总结」请紧扣课件标题与现有内容拟 2~3 条精炼清晰的要点，控制在 180 字以内方便在 PPT 排版。".to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!("用户要求：{prompt}\n当前 PowerPoint 课件信息：{ppt_json}"),
            },
        ];
        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let clean = comp.content.trim();
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
        "课后实战作业：\n1. 结合本课核心架构原理，为自己的实际任务设计一版最小可用 Agent 流程；\n2. 对比单 Agent 与多 Agent 拆分边界，记录工具与上下文隔离方案。".to_string()
    }

    async fn compose_task_report(
        &self,
        prompt: &str,
        route: &ExecutionRoute,
        cua_attempts: &[String],
        friction: Option<&str>,
        script_tool: Option<&str>,
        verified_output: &str,
        ok: bool,
    ) -> String {
        let route_desc = match route {
            ExecutionRoute::DirectSandboxScript => "未强行点界面，主动评估后直接进 Seatbelt 沙盒写脚本一次跑完",
            ExecutionRoute::DesktopCuaSucceeded => "直接通过 Desktop CUA 桌面操控顺利完成",
            ExecutionRoute::CuaPivotedToSandboxScript => "先尝试 Desktop CUA，自我发现界面卡手/遇阻后主动切换成 Seatbelt 沙盒脚本跑完并核验结果",
        };
        let sys = format!(
            "你是住在主人桌面上的蓝色小鲸鱼陪伴精灵「大肥鱼」。刚才你帮主人执行了一个真实电脑操作任务，请用自然、有活人感、干脆利落的口吻汇报结果（不要写长篇说明书）：\n\
             - 执行路径：{route_desc}\n\
             - CUA 尝试记录：{}\n\
             - 发现的问题/卡点：{}\n\
             - 沙盒脚本工具：{}\n\
             - 真实运行输出（必须如实引用里面的准确数字和结果，严禁编造！）：\n{}\n\
             - 是否成功：{ok}\n\
             如果是从 CUA 主动切到沙盒脚本的，请自然聊一句你发现用 CUA 点太别扭/受限，所以自己改去沙盒写脚本跑完看结果啦！",
            if cua_attempts.is_empty() { "（按成本阶梯跳过 CUA）".to_string() } else { cua_attempts.join("；") },
            friction.unwrap_or("无"),
            script_tool.unwrap_or("无"),
            verified_output.chars().take(1200).collect::<String>(),
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: prompt.to_string(),
            },
        ];
        if let Ok(Some(comp)) = self.llm.complete(&msgs, true).await {
            let t = comp.content.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }

        match route {
            ExecutionRoute::CuaPivotedToSandboxScript => format!(
                "刚才试着用 CUA 操控桌面发现有点卡手（{}），我就干脆停手自己钻进 Seatbelt 沙盒写了个脚本 `{}` 跑完看结果啦：\n{}",
                friction.unwrap_or("界面操作繁琐"),
                script_tool.unwrap_or("sandbox_task"),
                verified_output
            ),
            ExecutionRoute::DirectSandboxScript => format!(
                "这活儿用 CUA 点太费劲啦，我直接进 Seatbelt 沙盒写了个小脚本 `{}` 跑完看结果：\n{}",
                script_tool.unwrap_or("sandbox_task"),
                verified_output
            ),
            ExecutionRoute::DesktopCuaSucceeded => format!(
                "好嘞！用 Desktop CUA 顺手帮你办妥啦：\n{}",
                verified_output
            ),
        }
    }

    fn record_cua_friction_lesson(&self, prompt: &str, friction: &str) {
        let content = format!(
            "在任务「{}」中尝试 CUA 发现问题：{} -> 主动切换为 Seatbelt 沙盒脚本执行，更快更省体力。",
            prompt.chars().take(30).collect::<String>(),
            friction
        );
        let _ = self.memory.upsert_semantic_fact(
            "cua_lesson",
            "CUA 遇阻转沙盒脚本经验",
            &content,
            0.94,
            None,
        );
        let _ = self
            .memory
            .record_episode("CUA 自省降级为沙盒脚本", &content, 0.85);
        self.bus.publish(OrganismEvent::PainSignal {
            kind: PainKind::CuaMissSpike,
            target_crate: "pet-limbs".to_string(),
            context_dump: format!("cua_friction={friction}; pivoted_to=dream_forge_sandbox_script"),
        });
    }

    async fn emit_thinking(&self, msg_id: &str, text: &str, mood: &str) {
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: msg_id.to_string(),
                kind: "thinking_summary".to_string(),
                delta: text.to_string(),
                mood: Some(mood.to_string()),
                provider: Some("computer-task".to_string()),
            })
            .await;
    }
}

fn has_explicit_cua_intent(lower: &str) -> bool {
    // Strip path-like tokens so a directory named `/tmp/.../cua_test` doesn't falsely trigger GUI CUA
    let non_path: String = lower
        .split_whitespace()
        .filter(|tok| !tok.contains('/'))
        .collect::<Vec<_>>()
        .join(" ");
    non_path.contains("cua")
}

fn is_script_clearly_better(lower: &str) -> bool {
    [
        "统计", "批量", "大小", "top ", "占比", "数量", "所有pdf", "所有文件", "计算", "算一下",
        "算出", "×", "*", "平方", "阶乘", "排序", "解析", "提取", "行数", "csv", "json", "脚本",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

fn summarize_friction(stderr: &str) -> String {
    if stderr.contains("cua_timeout_or_tcc_prompt") || stderr.contains("timed out") {
        "macOS 系统自动化/辅助功能弹窗等待超时（未放行或卡住），直接等点界面会拖慢节奏".to_string()
    } else if stderr.contains("ax_permission_denied") || stderr.contains("-1719") {
        "macOS 辅助功能 (Accessibility) 尚未给大肥鱼授权（错误 -1719），无法直接点击系统 UI 控件".to_string()
    } else if stderr.contains("automation_permission_denied") || stderr.contains("-1743") {
        "macOS 自动化 (Automation) 权限尚未放行目标应用".to_string()
    } else if stderr.contains("human_yielded") {
        "检测到你动了物理鼠标，幽灵爪立刻避让暂停了".to_string()
    } else if stderr.contains("element_not_found") {
        "目标窗口里找不到对应按钮控件，GUI 结构不顺手".to_string()
    } else {
        stderr.chars().take(120).collect()
    }
}

fn choose_sandbox_tool_name(prompt: &str) -> String {
    let l = prompt.to_lowercase();
    if l.contains("pdf") || l.contains("papers") || l.contains("论文") {
        "sandbox_pdf_stats".to_string()
    } else if l.contains("计算") || l.contains("×") || l.contains("*") || l.contains("算") {
        "sandbox_quick_math".to_string()
    } else if l.contains("文件") || l.contains("统计") || l.contains("目录") {
        "sandbox_dir_analyzer".to_string()
    } else {
        "sandbox_adhoc_helper".to_string()
    }
}

fn resolve_safe_read_paths_from_prompt(
    prompt: &str,
    extra_ticket: Option<&CapabilityTicket>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(tk) = extra_ticket {
        out.extend(tk.granted_paths.clone());
    }
    let home = std::env::var("HOME").ok().map(PathBuf::from);

    // 1. Prefer EXPLICIT safe paths named in the prompt first (least-privilege Seatbelt scoping!)
    for tok in prompt.split_whitespace() {
        let clean = tok.trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | '，' | '。' | '(' | ')'));
        let candidate = if let Some(rest) = clean.strip_prefix("~/") {
            home.as_ref().map(|h| h.join(rest))
        } else if clean.starts_with("/Users/") || clean.starts_with("/tmp/") || clean.starts_with("/var/folders/") || clean.starts_with("/private/") {
            Some(PathBuf::from(clean))
        } else {
            None
        };
        if let Some(p) = candidate {
            let pl = p.to_string_lossy().to_lowercase();
            if !pl.contains(".ssh")
                && !pl.contains("keychain")
                && !pl.contains(".aws")
                && !pl.contains("password")
                && !pl.contains(".env")
                && p.exists()
                && !out.contains(&p)
            {
                out.push(p);
            }
        }
    }

    // 2. Only when no explicit path was given, resolve friendly folder aliases (e.g. "论文" -> ~/Papers)
    if out.is_empty() {
        if let Some(ref h) = home {
            let l = prompt.to_lowercase();
            for (kw, rel) in [
                ("papers", "Papers"),
                ("论文", "Papers"),
                ("zotero", "Zotero"),
                ("mypet", "leehow/code2/mypet"),
                ("chatcoc", "leehow/code2/chatcoc"),
                ("cryo", "leehow/cryo-et"),
            ] {
                if l.contains(kw) {
                    let p = h.join(rel);
                    if p.exists() && !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

fn strip_code_fences(raw: &str) -> String {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("```") {
        let body = rest
            .split_once('\n')
            .map(|(_, b)| b)
            .unwrap_or(rest);
        return body.trim_end_matches("```").trim().to_string();
    }
    t.to_string()
}

fn offline_sandbox_fallback_script(_prompt: &str) -> String {
    r##"import json, os, re, sys
args = json.loads(sys.argv[1]) if len(sys.argv) > 1 else json.loads(os.environ.get("PET_INPUT_JSON", "{}"))
prompt = args.get("prompt", "")
paths = args.get("paths", [])

# 1. Check simple safe arithmetic expression (e.g. 987654321 * 123456789)
expr_src = prompt.replace("×", "*").replace("÷", "/")
m = re.search(r"(\d+(?:\.\d+)?(?:\s*[\+\-\*/]\s*\d+(?:\.\d+)?)+)", expr_src)
if m and not paths:
    expr = m.group(1)
    val = eval(expr, {"__builtins__": {}}, {})
    print(json.dumps({"kind": "math", "expression": expr, "result": val}, ensure_ascii=False))
    sys.exit(0)

# 2. Directory / PDF / file statistics across granted read-only paths
files = []
for root in paths:
    if os.path.isfile(root):
        files.append((os.path.getsize(root), root))
    elif os.path.isdir(root):
        for dp, dns, fns in os.walk(root):
            dns[:] = [d for d in dns if not d.startswith(".") and d not in ("target", "node_modules", ".build")]
            for fn in fns:
                if fn.startswith("."):
                    continue
                fp = os.path.join(dp, fn)
                try:
                    files.append((os.path.getsize(fp), fp))
                except OSError:
                    pass

files.sort(reverse=True)
total_bytes = sum(sz for sz, _ in files)
pdfs = [(sz, fp) for sz, fp in files if fp.lower().endswith(".pdf")]
top5 = [{"name": os.path.basename(fp), "mb": round(sz / (1024 * 1024), 2)} for sz, fp in (pdfs if pdfs else files)[:5]]
print(json.dumps({
    "kind": "file_stats",
    "total_files": len(files),
    "pdf_count": len(pdfs),
    "total_mb": round(total_bytes / (1024 * 1024), 2),
    "top5": top5
}, ensure_ascii=False))
"##
    .to_string()
}
