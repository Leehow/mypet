use anyhow::{bail, Result};
use async_trait::async_trait;
use pet_spine::{
    BodyBridge, KernelMessage, LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::process::Command;

const DESTRUCTIVE_CUA_KEYWORDS: &[&str] = &[
    "delete", "trash", "remove", "pay", "checkout", "purchase", "send", "submit", "删除", "付款",
    "发送", "转账",
];

/// Track B of DualCUA: Desktop Collaborative GUI Limb.
/// - Prefers macOS Accessibility (`AXUIElement` via System Events) for semantic clicking
/// - Projects a translucent "Ghost Claw" cursor via SwiftUI before pointer actions
/// - Yields immediately if the host moves their physical mouse (`CuaUserYield`)
/// - Requires anthropomorphic Sign-Off Slip approval for destructive actions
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
}

#[async_trait]
impl LimbCapability for DesktopCuaLimb {
    fn limb_id(&self) -> &'static str {
        "desktop_cua"
    }

    fn estimated_stamina_cost(&self, _req: &LimbCallRequest) -> f32 {
        5.0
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
                    stderr: "Host rejected destructive Desktop CUA action on Sign-Off Slip.".to_string(),
                    stamina_cost: 1.0,
                    duration_ms: start.elapsed().as_millis() as u64,
                    requires_sign_off: true,
                    artifacts_hash: None,
                });
            }
        }

        let x = req.args.get("x").and_then(|v| v.as_f64()).unwrap_or(640.0);
        let y = req.args.get("y").and_then(|v| v.as_f64()).unwrap_or(400.0);
        let app = req.args.get("app").and_then(|v| v.as_str()).unwrap_or("");
        let label = req
            .args
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("UI 点击");

        // Display Ghost Claw indicator in SwiftUI overlay first
        let _ = self
            .body
            .emit(KernelMessage::GhostCursorCommand {
                visible: true,
                x,
                y,
                action_label: label.to_string(),
                clicking: false,
            })
            .await;

        // Give human 350ms reaction window — abort immediately if physical mouse moves!
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        if self.user_yield_flag.load(Ordering::SeqCst) {
            let _ = self
                .body
                .emit(KernelMessage::GhostCursorCommand {
                    visible: false,
                    x,
                    y,
                    action_label: "已避让宿主鼠标".to_string(),
                    clicking: false,
                })
                .await;
            return Ok(LimbCallResult {
                limb_name: self.limb_id().to_string(),
                tool_name: req.tool_name,
                success: false,
                stdout: String::new(),
                stderr: "Paused & yielded immediately because host moved physical mouse.".to_string(),
                stamina_cost: 1.5,
                duration_ms: start.elapsed().as_millis() as u64,
                requires_sign_off: false,
                artifacts_hash: None,
            });
        }

        // Semantic AXUIElement click via macOS System Events when app & button specified
        let stdout = if !app.is_empty() {
            if let Some(button) = req.args.get("button").and_then(|v| v.as_str()) {
                let script = format!(
                    r#"tell application "System Events" to tell process "{}" to click button "{}" of window 1"#,
                    app.replace('"', "\\\""),
                    button.replace('"', "\\\"")
                );
                let out = Command::new("osascript").args(["-e", &script]).output().await?;
                if !out.status.success() {
                    let _ = self
                        .body
                        .emit(KernelMessage::GhostCursorCommand {
                            visible: false,
                            x,
                            y,
                            action_label: String::new(),
                            clicking: false,
                        })
                        .await;
                    bail!(
                        "AXUIElement click failed: {}",
                        String::from_utf8_lossy(&out.stderr)
                    );
                }
                format!("Clicked AX button `{button}` in `{app}`")
            } else {
                format!("Focused `{app}` with Ghost Claw indicator at ({x:.0}, {y:.0})")
            }
        } else {
            format!("Ghost Claw action `{label}` dispatched at ({x:.0}, {y:.0})")
        };

        let _ = self
            .body
            .emit(KernelMessage::GhostCursorCommand {
                visible: false,
                x,
                y,
                action_label: String::new(),
                clicking: false,
            })
            .await;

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
