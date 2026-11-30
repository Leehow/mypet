use crate::events::{CapabilityTicket, OrganismEvent};
use crate::ipc::KernelMessage;
use crate::modulator::ModulatorSnapshot;
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Hot-pluggable endocrine gland contract (Section 5.3).
pub trait GlandPlugin: Send + Sync {
    fn id(&self) -> &'static str;
    fn tick(&mut self, dt_secs: f32, now_unix: u64, events: &[OrganismEvent]);
    fn modulate(&self, snapshot: &mut ModulatorSnapshot);
    fn export_state(&self) -> serde_json::Value;
    fn import_state(&mut self, state: serde_json::Value);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimbRiskLevel {
    Safe,
    Elevated,
    Destructive,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LimbCallRequest {
    pub tool_name: String,
    pub args: serde_json::Value,
    pub ticket: Option<CapabilityTicket>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LimbCallResult {
    pub limb_name: String,
    pub tool_name: String,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub stamina_cost: f32,
    pub duration_ms: u64,
    pub requires_sign_off: bool,
    pub artifacts_hash: Option<String>,
}

#[async_trait]
pub trait LimbCapability: Send + Sync {
    fn limb_id(&self) -> &'static str;
    fn estimated_stamina_cost(&self, req: &LimbCallRequest) -> f32;
    fn risk_level(&self, req: &LimbCallRequest) -> LimbRiskLevel;
    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult>;
}

/// Bridge from Ring 1 kernel to the outer body (real macos-shell via stem, or MockBody in Crucible).
#[async_trait]
pub trait BodyBridge: Send + Sync {
    async fn emit(&self, msg: KernelMessage) -> Result<()>;
    async fn request_sign_off(
        &self,
        kind: &str,
        title: &str,
        summary: &str,
        diff_preview: Option<String>,
        risk_level: &str,
    ) -> Result<bool>;
}

/// Virtual body used inside Crucible sandbox trials — blocks all real UI/hardware interaction.
#[derive(Clone, Default)]
pub struct MockBody {
    pub recorded_messages: Arc<Mutex<Vec<KernelMessage>>>,
    pub auto_approve_sign_offs: bool,
}

impl MockBody {
    pub fn new(auto_approve_sign_offs: bool) -> Self {
        Self {
            recorded_messages: Arc::new(Mutex::new(Vec::new())),
            auto_approve_sign_offs,
        }
    }

    pub fn messages(&self) -> Vec<KernelMessage> {
        self.recorded_messages.lock().unwrap().clone()
    }
}

#[async_trait]
impl BodyBridge for MockBody {
    async fn emit(&self, msg: KernelMessage) -> Result<()> {
        self.recorded_messages.lock().unwrap().push(msg);
        Ok(())
    }

    async fn request_sign_off(
        &self,
        kind: &str,
        title: &str,
        summary: &str,
        diff_preview: Option<String>,
        risk_level: &str,
    ) -> Result<bool> {
        self.recorded_messages
            .lock()
            .unwrap()
            .push(KernelMessage::SignOffRequest {
                request_id: "mock-signoff".to_string(),
                kind: kind.to_string(),
                title: title.to_string(),
                summary: summary.to_string(),
                diff_preview,
                risk_level: risk_level.to_string(),
            });
        Ok(self.auto_approve_sign_offs)
    }
}

/// Virtual limb harness used in Crucible clinical trials so no host commands run during surgery tests.
#[derive(Clone, Default)]
pub struct MockLimbs {
    pub calls: Arc<Mutex<Vec<LimbCallRequest>>>,
}

#[async_trait]
impl LimbCapability for MockLimbs {
    fn limb_id(&self) -> &'static str {
        "mock_limbs"
    }

    fn estimated_stamina_cost(&self, _req: &LimbCallRequest) -> f32 {
        0.5
    }

    fn risk_level(&self, _req: &LimbCallRequest) -> LimbRiskLevel {
        LimbRiskLevel::Safe
    }

    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        let tool_name = req.tool_name.clone();
        self.calls.lock().unwrap().push(req);
        Ok(LimbCallResult {
            limb_name: "mock_limbs".to_string(),
            tool_name,
            success: true,
            stdout: "[mock-limb-ok]".to_string(),
            stderr: String::new(),
            stamina_cost: 0.5,
            duration_ms: 1,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }
}
