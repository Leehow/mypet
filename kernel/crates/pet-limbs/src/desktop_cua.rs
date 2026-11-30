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
            "cua_inspect_desktop" => 1.5,
            "cua_open_app" => 2.5,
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
