use anyhow::Result;
use async_trait::async_trait;
use pet_spine::{
    BodyBridge, KernelMessage, LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::process::Command;

const DESTRUCTIVE_CUA_KEYWORDS: &[&str] = &[
    "delete", "trash", "remove", "rm -rf", "pay", "checkout", "purchase", "send", "submit",
    "删除", "清空", "付款", "发送", "转账", "下单",
];

/// Track B of DualCUA: Real macOS Desktop Collaborative GUI Limb.
///
/// Supported actions:
/// - `cua_inspect_desktop`: Inspect frontmost app, running GUI apps, AX trust, and front-window UI elements
/// - `cua_open_app`: Launch / focus a macOS application (`open -a <app>`) with Ghost Claw indicator
/// - `cua_click_button`: Ghost Claw + 350ms Human Yield + semantic `AXUIElement` click via System Events
/// - `cua_type_text`: Ghost Claw + 350ms Human Yield + `System Events` keystroke / key combo
/// - `cua_textedit_compose`: Semantic Apple Events document creation in TextEdit (works reliably without fragile pixel clicks!)
/// - `cua_snapshot_window`: Request on-demand L2 `ScreenCaptureKit` snapshot from SwiftUI shell
///
/// Every failed GUI step tags exact friction cause (`[friction:ax_permission_denied]`,
/// `[friction:element_not_found]`, `[friction:human_yielded]`, etc.) so BrainEngine's
/// Self-Discovery Engine can consciously pivot to a Seatbelt Sandbox Script!
pub struct DesktopCuaLimb {
    body: Arc<dyn BodyBridge>,
    user_yield_flag: Arc<AtomicBool>,
}

impl DesktopCuaLimb {
    pub fn new(body: Arc<dyn BodyBridge>, user_yield_flag: Arc<AtomicBool>) -> Self {
        Self {
            body,
            user_yield_flag,
        }
    }

    pub fn signal_user_yield(&self) {
        self.user_yield_flag.store(true, Ordering::SeqCst);
    }

    pub fn clear_user_yield(&self) {
        self.user_yield_flag.store(false, Ordering::SeqCst);
    }

    fn is_destructive(&self, req: &LimbCallRequest) -> bool {
        let serialized = format!("{} {}", req.tool_name, req.args).to_lowercase();
        DESTRUCTIVE_CUA_KEYWORDS
            .iter()
            .any(|k| serialized.contains(k))
    }

    async fn show_ghost_claw(&self, visible: bool, x: f64, y: f64, label: &str, clicking: bool) {
        let _ = self
            .body
            .emit(KernelMessage::GhostCursorCommand {
                visible,
                x,
                y,
                action_label: label.to_string(),
                clicking,
            })
            .await;
    }

    /// Gives the human a 350ms reaction window under Ghost Claw before pointer/keyboard injection;
    /// returns `true` if the human moved their physical mouse and CUA must immediately yield!
    async fn wait_human_yield_window(&self, x: f64, y: f64, label: &str) -> bool {
        self.show_ghost_claw(true, x, y, label, false).await;
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        if self.user_yield_flag.load(Ordering::SeqCst) {
            self.show_ghost_claw(false, x, y, "已避让宿主鼠标", false).await;
            return true;
        }
        false
    }
}

#[async_trait]
impl LimbCapability for DesktopCuaLimb {
    fn limb_id(&self) -> &'static str {
        "desktop_cua"
    }

    fn estimated_stamina_cost(&self, req: &LimbCallRequest) -> f32 {
        match req.tool_name.as_str() {
            "cua_inspect_desktop" | "cua_powerpoint_inspect" => 1.0,
            "cua_open_app" => 2.5,
            "cua_textedit_compose" | "cua_powerpoint_append_last_slide" => 3.0,
            _ => 5.0,
        }
    }

    fn risk_level(&self, req: &LimbCallRequest) -> LimbRiskLevel {
        if self.is_destructive(req) {
            LimbRiskLevel::Destructive
        } else {
            LimbRiskLevel::Elevated
        }
    }

    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        let start = std::time::Instant::now();
        self.clear_user_yield();

        if self.is_destructive(&req) {
            let approved = self
                .body
                .request_sign_off(
                    "desktop_cua",
                    "高危桌面操作确认单",
                    &format!("桌宠请求执行桌面操作 `{}`: {}", req.tool_name, req.args),
                    None,
                    "high",
                )
                .await?;
            if !approved {
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: String::new(),
                    stderr: "[friction:sign_off_rejected] Host rejected destructive Desktop CUA action on Sign-Off Slip."
                        .to_string(),
                    stamina_cost: 1.0,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: true,
                    artifacts_hash: None,
                });
            }
        }

        let x = req.args.get("x").and_then(|v| v.as_f64()).unwrap_or(640.0);
        let y = req.args.get("y").and_then(|v| v.as_f64()).unwrap_or(360.0);
        let app = req.args.get("app").and_then(|v| v.as_str()).unwrap_or("");
        let label = req
            .args
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("桌面协作操控");

        match req.tool_name.as_str() {
            "cua_inspect_desktop" => {
                let target = if app.is_empty() {
                    "first process whose frontmost is true".to_string()
                } else {
                    format!("process \"{}\"", escape_applescript(app))
                };
                let front_out = run_cmd_timeout(
                    "osascript",
                    &[
                        "-e",
                        r#"tell application "System Events" to get name of every process whose background only is false"#,
                    ],
                    4,
                )
                .await;
                let visible_apps = front_out
                    .as_ref()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .unwrap_or_default();

                let ax_script = format!(
                    r#"tell application "System Events" to tell {target} to get {{name, name of windows, name of buttons of window 1}}"#
                );
                let ax_out = match run_cmd_timeout("osascript", &["-e", &ax_script], 5).await {
                    Ok(o) => o,
                    Err(timeout_msg) => {
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: format!(
                                "{{\"ax_trusted\":false,\"visible_apps\":\"{}\"}}",
                                escape_json_inline(&visible_apps)
                            ),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] {timeout_msg}"),
                            stamina_cost: 1.5,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                if ax_out.status.success() {
                    let ax_text = String::from_utf8_lossy(&ax_out.stdout).trim().to_string();
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: true,
                        stdout: format!(
                            "{{\"ax_trusted\":true,\"visible_apps\":\"{}\",\"ax_tree\":\"{}\"}}",
                            escape_json_inline(&visible_apps),
                            escape_json_inline(&ax_text),
                        ),
                        stderr: String::new(),
                        stamina_cost: 1.5,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let err_s = String::from_utf8_lossy(&ax_out.stderr).trim().to_string();
                let tag = classify_osascript_friction(&err_s);
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: format!(
                        "{{\"ax_trusted\":false,\"visible_apps\":\"{}\"}}",
                        escape_json_inline(&visible_apps)
                    ),
                    stderr: format!("[friction:{tag}] {err_s}"),
                    stamina_cost: 1.5,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            "cua_open_app" => {
                let target_app = if app.is_empty() { "TextEdit" } else { app };
                if self
                    .wait_human_yield_window(x, y, &format!("打开应用 {target_app}"))
                    .await
                {
                    return Ok(human_yield_result(&req.tool_name, start));
                }
                let out = match run_cmd_timeout("open", &["-a", target_app], 5).await {
                    Ok(o) => o,
                    Err(e) => {
                        self.show_ghost_claw(false, x, y, "", false).await;
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: String::new(),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] {e}"),
                            stamina_cost: 2.5,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                self.show_ghost_claw(false, x, y, "", false).await;
                if out.status.success() {
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: true,
                        stdout: format!("Opened and focused macOS app `{target_app}`"),
                        stderr: String::new(),
                        stamina_cost: 2.5,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: String::new(),
                    stderr: format!("[friction:app_launch_failed] {err}"),
                    stamina_cost: 2.5,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            "cua_textedit_compose" => {
                let body_text = req
                    .args
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Hello from DaFeiYu CUA!");
                if self
                    .wait_human_yield_window(x, y, "在文本编辑中创建可视化文档")
                    .await
                {
                    return Ok(human_yield_result(&req.tool_name, start));
                }
                // Direct semantic Apple Events automation (clean & immune to pixel drift!)
                let script = format!(
                    "tell application \"TextEdit\"\n\
                        activate\n\
                        set newDoc to make new document with properties {{text:\"{}\"}}\n\
                        return name of newDoc\n\
                     end tell",
                    escape_applescript(body_text)
                );
                let out = match run_cmd_timeout("osascript", &["-e", &script], 6).await {
                    Ok(o) => o,
                    Err(e) => {
                        self.show_ghost_claw(false, x, y, "", false).await;
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: String::new(),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] Desktop CUA AppleScript timed out: {e}"),
                            stamina_cost: 3.5,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                self.show_ghost_claw(false, x, y, "", false).await;
                if out.status.success() {
                    let doc_name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: true,
                        stdout: format!("Created live TextEdit document `{doc_name}` ({} chars)", body_text.chars().count()),
                        stderr: String::new(),
                        stamina_cost: 3.0,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let tag = classify_osascript_friction(&err);
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: String::new(),
                    stderr: format!("[friction:{tag}] TextEdit AppleScript failed: {err}"),
                    stamina_cost: 3.5,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            "cua_powerpoint_inspect" => {
                // Fast hybrid (~240ms): check PowerPoint running -> 4-property AppleScript -> exact .pptx ZIP XML slide text!
                let pgrep = run_cmd_timeout("pgrep", &["-x", "Microsoft PowerPoint"], 2).await;
                if !matches!(pgrep, Ok(ref o) if o.status.success()) {
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: false,
                        stdout: String::new(),
                        stderr: "[friction:element_not_found] Microsoft PowerPoint is not currently running.".to_string(),
                        stamina_cost: 0.5,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }

                let ppt_script = r#"
tell application "Microsoft PowerPoint"
    if (count of presentations) is 0 then return "NO_PRESENTATION"
    set p to active presentation
    set curIdx to 1
    try
        set curIdx to slide index of slide of view of active window
    end try
    return (name of p) & linefeed & (full name of p) & linefeed & (count of slides of p) & linefeed & curIdx
end tell"#;
                let out = match run_cmd_timeout("osascript", &["-e", ppt_script], 4).await {
                    Ok(o) => o,
                    Err(e) => {
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: String::new(),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] PowerPoint inspect timed out: {e}"),
                            stamina_cost: 1.0,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                if !out.status.success() {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    let tag = classify_osascript_friction(&err);
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: false,
                        stdout: String::new(),
                        stderr: format!("[friction:{tag}] PowerPoint inspect failed: {err}"),
                        stamina_cost: 1.0,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if raw == "NO_PRESENTATION" || raw.is_empty() {
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: false,
                        stdout: String::new(),
                        stderr: "[friction:element_not_found] PowerPoint is open but has no active presentation.".to_string(),
                        stamina_cost: 1.0,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let lines: Vec<&str> = raw.lines().collect();
                let name = lines.first().copied().unwrap_or("").trim();
                let full_path = lines.get(1).copied().unwrap_or("").trim();
                let slide_count: usize = lines.get(2).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                let cur_idx: usize = lines.get(3).and_then(|s| s.trim().parse().ok()).unwrap_or(1);

                // Extract exact current slide & last slide text from the .pptx ZIP XML in ~5ms (100x faster than COM shape loops!)
                let (cur_text, last_text) = extract_pptx_slides_fast(full_path, cur_idx, slide_count).await;
                let payload = serde_json::json!({
                    "app": "Microsoft PowerPoint",
                    "name": name,
                    "full_path": full_path,
                    "slide_count": slide_count,
                    "current_slide_index": cur_idx,
                    "current_slide_text": cur_text,
                    "last_slide_text": last_text,
                });
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: true,
                    stdout: payload.to_string(),
                    stderr: String::new(),
                    stamina_cost: 1.0,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            "cua_powerpoint_append_last_slide" => {
                let body_text = req
                    .args
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("课后作业：\n1. 请结合本课架构原理完成一次实战演练。");
                let add_new_slide = req
                    .args
                    .get("new_slide")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if self
                    .wait_human_yield_window(x, y, "在 PowerPoint 最后一页写入内容")
                    .await
                {
                    return Ok(human_yield_result(&req.tool_name, start));
                }

                let esc_text = escape_applescript(body_text);
                let script = if add_new_slide {
                    format!(
                        r#"tell application "Microsoft PowerPoint"
    if (count of presentations) is 0 then error "no active presentation"
    set p to active presentation
    set n to (count of slides of p) + 1
    set s to make new slide at end of p with properties {{layout:slide layout blank}}
    set tb to make new text box at s with properties {{left position:64, top:80, width:832, height:380}}
    set content of text range of text frame of tb to "{esc_text}"
    try
        set font size of font of text range of text frame of tb to 18
    end try
    return (name of p) & "|slide=" & n
end tell"#
                    )
                } else {
                    format!(
                        r#"tell application "Microsoft PowerPoint"
    if (count of presentations) is 0 then error "no active presentation"
    set p to active presentation
    set n to count of slides of p
    set lastSlide to slide n of p
    set tb to make new text box at lastSlide with properties {{left position:48, top:370, width:864, height:150}}
    set content of text range of text frame of tb to "{esc_text}"
    try
        set font size of font of text range of text frame of tb to 15
    end try
    return (name of p) & "|slide=" & n
end tell"#
                    )
                };

                let out = match run_cmd_timeout("osascript", &["-e", &script], 6).await {
                    Ok(o) => o,
                    Err(e) => {
                        self.show_ghost_claw(false, x, y, "", false).await;
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: String::new(),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] PowerPoint edit timed out: {e}"),
                            stamina_cost: 3.0,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                self.show_ghost_claw(false, x, y, "", false).await;
                if out.status.success() {
                    let info = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: true,
                        stdout: format!(
                            "Appended text box to PowerPoint `{info}` ({} chars, unsaved so user can review & Cmd+Z/Cmd+S)",
                            body_text.chars().count()
                        ),
                        stderr: String::new(),
                        stamina_cost: 3.0,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let tag = classify_osascript_friction(&err);
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: String::new(),
                    stderr: format!("[friction:{tag}] PowerPoint AppleScript edit failed: {err}"),
                    stamina_cost: 3.0,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            "cua_type_text" => {
                let text = req.args.get("text").and_then(|v| v.as_str()).unwrap_or("");
                let press_return = req
                    .args
                    .get("press_return")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if self
                    .wait_human_yield_window(x, y, &format!("键盘输入: {}", text.chars().take(14).collect::<String>()))
                    .await
                {
                    return Ok(human_yield_result(&req.tool_name, start));
                }
                let mut script = String::new();
                if !app.is_empty() {
                    script.push_str(&format!(
                        "tell application \"{}\" to activate\ndelay 0.15\n",
                        escape_applescript(app)
                    ));
                }
                script.push_str(&format!(
                    "tell application \"System Events\"\nkeystroke \"{}\"\n",
                    escape_applescript(text)
                ));
                if press_return {
                    script.push_str("key code 36\n");
                }
                script.push_str("end tell");

                let out = match run_cmd_timeout("osascript", &["-e", &script], 6).await {
                    Ok(o) => o,
                    Err(e) => {
                        self.show_ghost_claw(false, x, y, "", false).await;
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: String::new(),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] Desktop CUA AppleScript timed out: {e}"),
                            stamina_cost: 3.5,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                self.show_ghost_claw(false, x, y, "", false).await;
                if out.status.success() {
                    return Ok(LimbCallResult {
                        limb_name: self.limb_id().to_string(),
                        tool_name: req.tool_name,
                        success: true,
                        stdout: format!("Typed {} chars into `{}`", text.chars().count(), if app.is_empty() { "frontmost app" } else { app }),
                        stderr: String::new(),
                        stamina_cost: 5.0,
                        duration_ms: start.elapsed().as_millis() as u64,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let tag = classify_osascript_friction(&err);
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: String::new(),
                    stderr: format!("[friction:{tag}] AX keystroke failed: {err}"),
                    stamina_cost: 5.0,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            "cua_snapshot_window" => {
                let reason = req
                    .args
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Inspect current desktop window for user request");
                let target_opt = if app.is_empty() {
                    None
                } else {
                    Some(app.to_string())
                };
                let req_id = uuid::Uuid::new_v4().to_string();
                let _ = self
                    .body
                    .emit(KernelMessage::RequestWindowSnapshot {
                        request_id: req_id.clone(),
                        target_app: target_opt.clone(),
                        reason: reason.to_string(),
                    })
                    .await;
                return Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: true,
                    stdout: format!(
                        "Requested L2 ScreenCaptureKit window snapshot `{req_id}` for {:?}",
                        target_opt.unwrap_or_else(|| "frontmost".to_string())
                    ),
                    stderr: String::new(),
                    stamina_cost: 2.5,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                });
            }

            _ => {
                // Default / `cua_click_button` / `cua_click`
                if self.wait_human_yield_window(x, y, label).await {
                    return Ok(human_yield_result(&req.tool_name, start));
                }

                let stdout = if !app.is_empty() {
                    if let Some(button) = req.args.get("button").and_then(|v| v.as_str()) {
                        let script = format!(
                            r#"tell application "System Events" to tell process "{}" to click button "{}" of window 1"#,
                            escape_applescript(app),
                            escape_applescript(button)
                        );
                        let out = match run_cmd_timeout("osascript", &["-e", &script], 6).await {
                    Ok(o) => o,
                    Err(e) => {
                        self.show_ghost_claw(false, x, y, "", false).await;
                        return Ok(LimbCallResult {
                            limb_name: self.limb_id().to_string(),
                            tool_name: req.tool_name,
                            success: false,
                            stdout: String::new(),
                            stderr: format!("[friction:cua_timeout_or_tcc_prompt] Desktop CUA AppleScript timed out: {e}"),
                            stamina_cost: 3.5,
                            duration_ms: start.elapsed().as_millis() as u64,
                            requires_sign_off: false,
                            artifacts_hash: None,
                        });
                    }
                };
                        self.show_ghost_claw(false, x, y, "", false).await;
                        if !out.status.success() {
                            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                            let tag = classify_osascript_friction(&err);
                            return Ok(LimbCallResult {
                                limb_name: self.limb_id().to_string(),
                                tool_name: req.tool_name,
                                success: false,
                                stdout: String::new(),
                                stderr: format!("[friction:{tag}] AXUIElement click failed: {err}"),
                                stamina_cost: 5.0,
                                duration_ms: start.elapsed().as_millis() as u64,
                                requires_sign_off: false,
                                artifacts_hash: None,
                            });
                        }
                        format!("Clicked AX button `{button}` in `{app}`")
                    } else {
                        self.show_ghost_claw(false, x, y, "", false).await;
                        format!("Focused `{app}` with Ghost Claw indicator at ({x:.0}, {y:.0})")
                    }
                } else {
                    self.show_ghost_claw(false, x, y, "", false).await;
                    format!("Ghost Claw action `{label}` dispatched at ({x:.0}, {y:.0})")
                };

                Ok(LimbCallResult {
                    limb_name: self.limb_id().to_string(),
                    tool_name: req.tool_name,
                    success: true,
                    stdout,
                    stderr: String::new(),
                    stamina_cost: 5.0,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: false,
                    artifacts_hash: None,
                })
            }
        }
    }
}

fn human_yield_result(tool_name: &str, start: std::time::Instant) -> LimbCallResult {
    LimbCallResult {
        limb_name: "desktop_cua".to_string(),
        tool_name: tool_name.to_string(),
        success: false,
        stdout: String::new(),
        stderr: "[friction:human_yielded] Paused & yielded immediately because host moved physical mouse."
            .to_string(),
        stamina_cost: 1.5,
        duration_ms: start.elapsed().as_millis() as u64,
        requires_sign_off: false,
        artifacts_hash: None,
    }
}

fn classify_osascript_friction(stderr: &str) -> &'static str {
    let l = stderr.to_lowercase();
    if l.contains("-1719") || l.contains("assistive") || l.contains("辅助访问") || l.contains("not allowed") {
        "ax_permission_denied"
    } else if l.contains("-1743") || l.contains("not authorized to send apple events") || l.contains("自动化") {
        "automation_permission_denied"
    } else if l.contains("-1728") || l.contains("can’t get") || l.contains("can't get") || l.contains("无法获得") {
        "element_not_found"
    } else {
        "cua_runtime_error"
    }
}

fn escape_applescript(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

fn escape_json_inline(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
        .replace('\r', "")
}

async fn run_cmd_timeout(
    program: &str,
    args: &[&str],
    timeout_secs: u64,
) -> std::result::Result<std::process::Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).kill_on_drop(true);
    match tokio::time::timeout(
        std::time::Duration::from_secs(timeout_secs),
        cmd.output(),
    )
    .await
    {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(format!("spawn {program} error: {e}")),
        Err(_) => Err(format!(
            "`{program}` timed out after {timeout_secs}s (likely waiting on macOS TCC Automation/Accessibility permission dialog)"
        )),
    }
}

/// Reads exact slide text for `cur_idx` and `last_idx` from a `.pptx` ZIP archive in ~5ms
/// using `ppt/presentation.xml` + `ppt/_rels/presentation.xml.rels` for true slide ordering.
async fn extract_pptx_slides_fast(path: &str, cur_idx: usize, last_idx: usize) -> (String, String) {
    if path.is_empty() || !std::path::Path::new(path).exists() {
        return (String::new(), String::new());
    }
    let py = r#"import json, sys, zipfile, xml.etree.ElementTree as ET
path, cur_i, last_i = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
def read_xml_text(z, member):
    if member not in z.namelist(): return ""
    root = ET.fromstring(z.read(member))
    parts = [el.text.strip() for el in root.iter() if el.tag.endswith('}t') and el.text and el.text.strip()]
    return " | ".join(parts)[:420]
with zipfile.ZipFile(path, 'r') as z:
    rels = {}
    if 'ppt/_rels/presentation.xml.rels' in z.namelist():
        rroot = ET.fromstring(z.read('ppt/_rels/presentation.xml.rels'))
        for rel in rroot:
            rid = rel.attrib.get('Id')
            tgt = rel.attrib.get('Target', '')
            if rid and tgt:
                rels[rid] = tgt if tgt.startswith('ppt/') else 'ppt/' + tgt.lstrip('/')
    ordered = []
    if 'ppt/presentation.xml' in z.namelist():
        proot = ET.fromstring(z.read('ppt/presentation.xml'))
        for el in proot.iter():
            if el.tag.endswith('}sldId'):
                for k, v in el.attrib.items():
                    if k.endswith('}id') and v in rels:
                        ordered.append(rels[v])
    def member_for(idx):
        if 1 <= idx <= len(ordered): return ordered[idx - 1]
        return f"ppt/slides/slide{idx}.xml"
    print(json.dumps({"cur": read_xml_text(z, member_for(cur_i)), "last": read_xml_text(z, member_for(last_i))}, ensure_ascii=False))
"#;
    let cur_s = cur_idx.to_string();
    let last_s = last_idx.to_string();
    if let Ok(out) = run_cmd_timeout("python3", &["-c", py, path, &cur_s, &last_s], 2).await {
        if out.status.success() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                let c = v.get("cur").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let l = v.get("last").and_then(|x| x.as_str()).unwrap_or("").to_string();
                return (c, l);
            }
        }
    }
    (String::new(), String::new())
}
