use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PetConfig {
    pub organism: OrganismConfig,
    pub duty_roster: DutyRosterConfig,
    pub hormone_cycle: HormoneCycleConfig,
    pub llm: LlmConfig,
    pub tts: TtsConfig,
    pub headless_browser: HeadlessBrowserConfig,
    pub evolver: EvolverConfig,
    pub remote: RemoteConfig,
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            organism: OrganismConfig::default(),
            duty_roster: DutyRosterConfig::default(),
            hormone_cycle: HormoneCycleConfig::default(),
            llm: LlmConfig::default(),
            tts: TtsConfig::default(),
            headless_browser: HeadlessBrowserConfig::default(),
            evolver: EvolverConfig::default(),
            remote: RemoteConfig::default(),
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
    /// Public bookshelf directories (relative to `$HOME` or absolute) DaFeiYu is authorized to explore freely
    pub exploration_allow_dirs: Vec<String>,
    /// Private drawers (path substrings or dirs) DaFeiYu MUST NEVER read without explicit host grant
    pub exploration_private_dirs: Vec<String>,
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
            exploration_allow_dirs: vec![
                "Papers".to_string(),
                "Zotero".to_string(),
                "Calibre Library".to_string(),
                "MinerU".to_string(),
            ],
            exploration_private_dirs: vec![
                ".ssh".to_string(),
                ".gnupg".to_string(),
                "Keychain".to_string(),
                "Private".to_string(),
                "Secret".to_string(),
                "Personal".to_string(),
                "Tax".to_string(),
                "Finance".to_string(),
                "Bank".to_string(),
                "日记".to_string(),
                "隐私".to_string(),
                "密码".to_string(),
            ],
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
    /// Active provider: "auto" | "grok-cli" | "opencode-go" | "openai-compat" | "ollama" | "offline"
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
    /// Generic OpenAI-compatible gateway (OpenAI, JellyToken, DeepSeek, Qwen, OpenRouter, Ollama, vLLM, etc.)
    pub openai_base_url: String,
    pub openai_api_key: String,
    pub openai_model: String,
    /// Empty or "default" omits `reasoning_effort` for maximum compatibility across OpenAI-compat gateways
    pub openai_reasoning: String,
    /// TypeSafe Jev System-1 fast parallel classifier (`JEV_API_KEY`, ~0.3s; optional)
    pub jev_api_key: String,
    pub jev_model: String,
    /// Decoupled System-1 decision/screening backend: "auto" | "jev" | "llm" | "heuristic"
    /// - "auto": prefer TypeSafe Jev (~0.3s) if key configured, else fall back to active LLM JSON classifier (~1-2s), else local rules
    /// - "llm": always use active LLM as closed-set selector/filter (no Jev required)
    /// - "jev": TypeSafe Jev -> local heuristic fallback
    /// - "heuristic": pure deterministic local rules (0ms, zero extra calls)
    pub decision_backend: String,
    /// Live web search mode: "auto" | "headless" | "grok" | "off"
    /// - "auto": uses Grok native search only when Grok is the active primary engine; otherwise uses built-in Headless Browser Search Skill!
    /// - "headless": always use built-in Headless Browser Search Skill (DecisionEngine filter + CDP read + active LLM synthesis)
    /// - "grok": prefer Grok native search when logged in, falling back to Headless Browser Search Skill
    /// - "off": disable automatic web search (explicit URLs still open on demand)
    pub web_search_mode: String,
    /// Fast auxiliary provider for background summaries ("auto" | "openai-compat" | "opencode-go" | "grok-cli" | ...)
    pub aux_provider: String,
    /// Legacy custom OpenAI-compatible / Ollama base URL (fallback when `openai_base_url` is empty)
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
            openai_base_url: "https://api.openai.com/v1".to_string(),
            openai_api_key: String::new(),
            openai_model: "gpt-4o-mini".to_string(),
            openai_reasoning: String::new(),
            jev_api_key: String::new(),
            jev_model: "jev-1.13.0".to_string(),
            decision_backend: "auto".to_string(),
            web_search_mode: "auto".to_string(),
            aux_provider: "auto".to_string(),
            base_url: String::new(),
            timeout_secs: 180,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TtsConfig {
    /// Master switch for DaFeiYu voice playback
    pub enabled: bool,
    /// Speak assistant replies automatically
    pub speak_replies: bool,
    /// Speak proactive nudges & feeding/petting responses
    pub speak_proactive: bool,
    /// Play subtle cute sound effects on interactions (pet/feed/pop)
    pub cute_sfx_enabled: bool,
    /// Provider identifier (currently "jellytoken")
    pub provider: String,
    /// JellyToken AI Service base URL (`https://aiservice.jellytoken.com`)
    pub base_url: String,
    /// JellyToken API key (`uas_...`; falls back to `JELLYTOKEN_API_KEY` env var)
    pub api_key: String,
    /// JellyToken audio model key (`qwen-audio-3.1-tts-flash`)
    pub model_key: String,
    /// Designed/cloned voice reference (`voice://<voiceId>`) required by `qwen-audio-3.1-tts-flash`
    pub voice_ref: String,
    /// Human-readable voice name
    pub voice_name: String,
    /// Design prompt used when creating a new cute voice via `POST /api/ai/voices`
    pub voice_design_prompt: String,
    pub speed: f32,
    pub pitch: f32,
    pub volume: f32,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            speak_replies: true,
            speak_proactive: true,
            cute_sfx_enabled: true,
            provider: "jellytoken".to_string(),
            base_url: "https://aiservice.jellytoken.com".to_string(),
            api_key: String::new(),
            model_key: "qwen-audio-3.1-tts-flash".to_string(),
            voice_ref: String::new(),
            voice_name: "大肥鱼-软糯萌音".to_string(),
            voice_design_prompt: "软糯可爱的元气二次元小萝莉少女音，声线甜美清亮带一点俏皮奶气和尾音上扬的撒娇感，吐字清晰自然，像古灵精怪的小桌宠".to_string(),
            speed: 1.05,
            pitch: 1.04,
            volume: 0.85,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    /// Relay origin compatible with PipiUI/ChatCOC Host API v2 (default `https://remote.deepwood.cn`)
    pub relay_origin: String,
    /// App UI slug registered under relay `PIPIUI_APP_UI_DIR` (default `dafeiyu`)
    pub ui_name: String,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            relay_origin: "https://remote.deepwood.cn".to_string(),
            ui_name: "dafeiyu".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_config_ignores_legacy_agy_keys() {
        let toml = r#"
[remote]
relay_origin = "https://remote.deepwood.cn"
ui_name = "dafeiyu"
agy_allowed_roots = ["workspace/demo"]
agy_default_mode = "accept-edits"
agy_require_signoff_for_edits = true
"#;
        let cfg: PetConfig = toml::from_str(toml).expect("legacy agy_* keys should deserialize");
        assert_eq!(cfg.remote.relay_origin, "https://remote.deepwood.cn");
        assert_eq!(cfg.remote.ui_name, "dafeiyu");
    }
}
