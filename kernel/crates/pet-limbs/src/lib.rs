pub mod desktop_cua;
pub mod dream_forge;
pub mod headless_browser;
pub mod local_harvester;

pub use desktop_cua::*;
pub use dream_forge::*;
pub use headless_browser::*;
pub use local_harvester::*;

use anyhow::Result;
use pet_memory::MemoryStore;
use pet_spine::{
    BodyBridge, HeadlessBrowserConfig, LimbCallRequest, LimbCallResult, LimbCapability,
    LimbRiskLevel, NeuralBus, OrganismEvent, PetPaths,
};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Unified Limb Dispatcher implementing the biological cost ladder:
/// 1. Native macOS CLI (`LocalHarvester` · 0.5 ATP)
/// 2. Compiled Wasm / Workbench Script (`DreamForge` · 0.4 ~ 5.0 ATP)
/// 3. Built-in Silent Headless Browser (`SilentHeadlessBrowser` · 0.6 ATP)
/// 4. Desktop Collaborative CUA (`DesktopCuaLimb` · 5.0 ATP)
pub struct LimbSystem {
    pub harvester: Arc<LocalHarvester>,
    pub forge: Arc<DreamForge>,
    pub browser: Arc<SilentHeadlessBrowser>,
    pub desktop_cua: Arc<DesktopCuaLimb>,
    body: Arc<dyn BodyBridge>,
    bus: NeuralBus,
    memory: MemoryStore,
}

impl LimbSystem {
    pub fn new(
        paths: PetPaths,
        memory: MemoryStore,
        bus: NeuralBus,
        body: Arc<dyn BodyBridge>,
        browser_cfg: HeadlessBrowserConfig,
        repo_root: Option<PathBuf>,
        cua_yield_flag: Arc<AtomicBool>,
    ) -> Result<Self> {
        Ok(Self {
            harvester: Arc::new(LocalHarvester::new(memory.clone())),
            forge: Arc::new(DreamForge::new(paths.clone(), memory.clone(), repo_root)?),
            browser: Arc::new(SilentHeadlessBrowser::new(paths, browser_cfg)),
            desktop_cua: Arc::new(DesktopCuaLimb::new(body.clone(), cua_yield_flag)),
            body,
            bus,
            memory,
        })
    }

    pub async fn dispatch(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        let name = req.tool_name.clone();

        let result = if name.starts_with("headless_") {
            self.browser.execute(req).await?
        } else if name.starts_with("cua_") {
            self.desktop_cua.execute(req).await?
        } else if name == "create_script" {
            self.forge.execute(req).await?
        } else if let Some(tool) = self.memory.get_tool_by_name(&name)? {
            match tool.active_tier.as_str() {
                "compiled_wasm" | "compiled_rust" | "draft_script" | "upgraded_script" => {
                    self.forge.execute(req).await?
                }
                _ => self.execute_harvester_checked(req).await?,
            }
        } else {
            self.execute_harvester_checked(req).await?
        };

        // Always bill the Endocrine system via the Neural Bus
        self.bus.publish(OrganismEvent::MetabolicBill {
            source_limb: result.limb_name.clone(),
            stamina_spent: result.stamina_cost,
            tokens_used: 0,
            success: result.success,
            duration_ms: result.duration_ms,
        });

        Ok(result)
    }

    async fn execute_harvester_checked(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        if self.harvester.risk_level(&req) == LimbRiskLevel::Destructive {
            let approved = self
                .body
                .request_sign_off(
                    "destructive_cli",
                    "高危本机命令确认单",
                    &format!("请求执行高危命令 `{}` 参数: {}", req.tool_name, req.args),
                    None,
                    "critical",
                )
                .await?;
            if !approved {
                return Ok(LimbCallResult {
                    limb_name: "local_harvester".to_string(),
                    tool_name: req.tool_name,
                    success: false,
                    stdout: String::new(),
                    stderr: "Host rejected destructive CLI command via Sign-Off Slip.".to_string(),
                    stamina_cost: 0.2,
                    duration_ms: 0,
                    requires_sign_off: true,
                    artifacts_hash: None,
                });
            }
        }
        self.harvester.execute(req).await
    }
}
