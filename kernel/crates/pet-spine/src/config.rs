use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PetConfig {
    pub organism: OrganismConfig,
    pub duty_roster: DutyRosterConfig,
    pub hormone_cycle: HormoneCycleConfig,
    pub llm: LlmConfig,
    pub headless_browser: HeadlessBrowserConfig,
    pub evolver: EvolverConfig,
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            organism: OrganismConfig::default(),
            duty_roster: DutyRosterConfig::default(),
            hormone_cycle: HormoneCycleConfig::default(),
            llm: LlmConfig::default(),
            headless_browser: HeadlessBrowserConfig::default(),
            evolver: EvolverConfig::default(),
        }
    }
}

impl PetConfig {
    pub fn load_or_default(path: &Path) -> Self {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(cfg) = toml::from_str::<PetConfig>(&raw) {
                return cfg;
            }
        }
        Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvolutionMode {
    Conservative,
    Autonomous,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct OrganismConfig {
    pub name: String,
    pub archetype: String,
    pub evolution_mode: EvolutionMode,
    pub post_op_observation_secs: u64,
    /// Allow DaFeiYu to proactively reach out and start casual chats when bored/missing the host
    pub proactive_chat_enabled: bool,
    /// Minimum quiet seconds before DaFeiYu initiates her first casual nudge
    pub proactive_min_silence_secs: u64,
}

impl Default for OrganismConfig {
    fn default() -> Self {
        Self {
            name: "大肥鱼".to_string(),
            archetype: "geek_builder".to_string(),
            evolution_mode: EvolutionMode::Conservative,
            post_op_observation_secs: 1800,
            proactive_chat_enabled: true,
            proactive_min_silence_secs: 180,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DutyRosterConfig {
    /// 0 = Monday .. 6 = Sunday
    pub workdays: Vec<u8>,
    pub start_hour: u8,
    pub start_minute: u8,
    pub end_hour: u8,
    pub end_minute: u8,
}

impl Default for DutyRosterConfig {
    fn default() -> Self {
        Self {
            workdays: vec![0, 1, 2, 3, 4],
            start_hour: 9,
            start_minute: 30,
            end_hour: 18,
            end_minute: 30,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct HormoneCycleConfig {
    pub enabled: bool,
    pub cycle_length_days: u32,
    pub initial_day: u32,
}

impl Default for HormoneCycleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cycle_length_days: 28,
            initial_day: 10,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// Active provider: "auto" | "grok-cli" | "opencode-go" | "openai" | "ollama" | "offline"
    pub provider: String,
    /// Optional explicit model override; empty uses provider default
    pub model: String,
    /// Optional explicit reasoning effort override ("none" | "low" | "medium" | "high")
    pub reasoning_effort: String,
    /// Grok CLI proxy settings (`~/.grok/auth.json` via `grok login`)
    pub grok_model: String,
    pub grok_reasoning: String,
    /// OpenCode Go settings (`https://opencode.ai/inference/go/v1`, `OPENCODE_GO_API_KEY`)
    pub opencode_model: String,
    pub opencode_reasoning: String,
    pub opencode_api_key: String,
    /// TypeSafe Jev System-1 fast parallel classifier (`JEV_API_KEY`, ~0.3s)
    pub jev_api_key: String,
    pub jev_model: String,
    /// Fast auxiliary provider for background summaries ("auto" | "opencode-go" | "grok-cli" | ...)
    pub aux_provider: String,
    /// Custom OpenAI-compatible / Ollama base URL
    pub base_url: String,
    pub timeout_secs: u64,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: "auto".to_string(),
            model: String::new(),
            reasoning_effort: String::new(),
            grok_model: "grok-4.7-build-fast".to_string(),
            grok_reasoning: "low".to_string(),
            opencode_model: "deepseek-v4.1-flash".to_string(),
            opencode_reasoning: "none".to_string(),
            opencode_api_key: String::new(),
            jev_api_key: String::new(),
            jev_model: "jev-1.13.0".to_string(),
            aux_provider: "auto".to_string(),
            base_url: String::new(),
            timeout_secs: 180,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct HeadlessBrowserConfig {
    pub enabled: bool,
    pub chrome_path: String,
    pub idle_surf_enabled: bool,
    pub surf_interval_secs: u64,
    pub seed_urls: Vec<String>,
    pub blocked_domains: Vec<String>,
}

impl Default for HeadlessBrowserConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            chrome_path: String::new(),
            idle_surf_enabled: true,
            surf_interval_secs: 180,
            seed_urls: vec![
                "https://news.ycombinator.com/".to_string(),
                "https://github.com/trending".to_string(),
                "https://lobste.rs/".to_string(),
                "https://blog.rust-lang.org/".to_string(),
            ],
            blocked_domains: vec![
                "1password.com".to_string(),
                "icloud.com".to_string(),
                "paypal.com".to_string(),
            ],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EvolverConfig {
    pub surgeon: String,
    pub repo_root: String,
}

impl Default for EvolverConfig {
    fn default() -> Self {
        Self {
            surgeon: "agy".to_string(),
            repo_root: String::new(),
        }
    }
}
