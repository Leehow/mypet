use anyhow::{bail, Result};
use futures_util::StreamExt;
use pet_spine::LlmConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

pub const GROK_PROXY_URL: &str = "https://cli-chat-proxy.grok.com/v1/chat/completions";
pub const GROK_RESPONSES_URL: &str = "https://cli-chat-proxy.grok.com/v1/responses";
pub const OPENCODE_GO_BASE_URL: &str = "https://opencode.ai/inference/go/v1";
pub const DEFAULT_GROK_MODEL: &str = "grok-4.7-build-fast";
pub const DEFAULT_OPENCODE_MODEL: &str = "deepseek-v4.1-flash";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug)]
pub enum LlmStreamChunk {
    /// Visible answer text delta streamed directly to user bubble
    TextDelta(String),
    /// Reasoning/thinking text delta (from models emitting reasoning_content / reasoning / thinking)
    ReasoningDelta(String),
    /// Native server-side tool status (e.g., Grok `web_search` / `x_search` live progress)
    StatusHint { label: String, provider: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LlmCompletion {
    pub content: String,
    pub tokens_used: u64,
    pub provider_used: String,
    pub model_used: String,
    pub first_token_ms: Option<u64>,
    pub total_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolvedProvider {
    /// Grok CLI chat proxy (`cli-chat-proxy.grok.com`) using `~/.grok/auth.json` from `grok login`.
    GrokCli {
        model: String,
        reasoning_effort: Option<String>,
    },
    /// OpenCode Go (`https://opencode.ai/inference/go/v1`), default `deepseek-v4.1-flash` (`reasoning_effort: none`).
    OpenCodeGo {
        model: String,
        reasoning_effort: Option<String>,
        api_key: String,
    },
    /// Generic OpenAI-compatible gateway (OpenAI, Yunwu, local Ollama, etc.).
    OpenAiCompat {
        base_url: String,
        api_key: String,
        model: String,
        reasoning_effort: Option<String>,
    },
    /// Local bionic fallback when no remote provider credentials are active.
    Offline,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderReadiness {
    pub active_provider: String,
    pub grok_ready: bool,
    pub grok_cli_version: Option<String>,
    pub opencode_go_ready: bool,
    pub openai_compat_ready: bool,
    pub jev_ready: bool,
    pub decision_backend: String,
    pub web_search_mode: String,
}

/// Multi-provider streaming LLM client supporting:
/// - `grok-cli` (`grok-4.7-build-fast`, reads `~/.grok/auth.json`, SSE chat completions)
/// - `opencode-go` (`deepseek-v4.1-flash`, `OPENCODE_GO_API_KEY`, `reasoning_effort: "none"`, SSE)
/// - Generic OpenAI-compatible endpoints & Ollama
/// - Graceful offline fallback
///
/// Mirrors `chatcoc/crates/coc-llm`: never sends `temperature` or `top_p` (rejected by Grok/OpenCode endpoints).
pub struct LlmClient {
    config: Arc<RwLock<LlmConfig>>,
    runtime_switched: Arc<RwLock<bool>>,
    http: reqwest::Client,
}

impl LlmClient {
    pub fn new(config: LlmConfig) -> Self {
        let timeout = Duration::from_secs(config.timeout_secs.max(30));
        let http = reqwest::Client::builder()
            .pool_idle_timeout(Duration::from_secs(300))
            .tcp_keepalive(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .timeout(timeout)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            config: Arc::new(RwLock::new(config)),
            runtime_switched: Arc::new(RwLock::new(false)),
            http,
        }
    }

    pub fn reload_config(&self, new_cfg: LlmConfig) -> ProviderReadiness {
        *self.config.write().unwrap() = new_cfg;
        *self.runtime_switched.write().unwrap() = true;
        self.readiness()
    }

    pub fn switch_provider(
        &self,
        provider: &str,
        model: Option<String>,
        reasoning_effort: Option<String>,
    ) -> ProviderReadiness {
        {
            let mut cfg = self.config.write().unwrap();
            cfg.provider = normalize_provider_alias(provider).to_string();
            cfg.model = model.unwrap_or_default();
            cfg.reasoning_effort = reasoning_effort.unwrap_or_default();
        }
        *self.runtime_switched.write().unwrap() = true;
        self.readiness()
    }

    pub fn is_auto_mode(&self) -> bool {
        let cfg = self.config.read().unwrap();
        normalize_provider_alias(&cfg.provider) == "auto"
    }

    pub fn readiness(&self) -> ProviderReadiness {
        let cfg = self.config.read().unwrap().clone();
        let resolved = self.resolve_provider(&cfg, false);
        let active = match resolved {
            ResolvedProvider::GrokCli { ref model, .. } => format!("grok-cli ({model})"),
            ResolvedProvider::OpenCodeGo { ref model, .. } => format!("opencode-go ({model})"),
            ResolvedProvider::OpenAiCompat { ref model, .. } => format!("openai-compat ({model})"),
            ResolvedProvider::Offline => "offline".to_string(),
        };
        let jev_ready = !cfg.jev_api_key.trim().is_empty()
            || std::env::var("JEV_API_KEY")
                .ok()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        ProviderReadiness {
            active_provider: active,
            grok_ready: grok_token().is_ok(),
            grok_cli_version: grok_cli_version(),
            opencode_go_ready: resolve_opencode_api_key(&cfg).is_some(),
            openai_compat_ready: resolve_openai_compat(&cfg, None, None).is_some(),
            jev_ready,
            decision_backend: normalize_decision_backend(&cfg.decision_backend).to_string(),
            web_search_mode: normalize_web_search_mode(&cfg.web_search_mode).to_string(),
        }
    }

    /// Resolves active provider according to runtime switches, env overrides (`PET_LLM_PROVIDER` / `PET_LLM_MODEL` / `PET_LLM_REASONING`),
    /// config (`~/.pet/live/config.toml`), and `prefer_fast` (e.g. low-stamina or background aux tasks prefer DeepSeek V4.1 Flash).
    pub fn resolve_provider(&self, cfg: &LlmConfig, prefer_fast: bool) -> ResolvedProvider {
        let switched = *self.runtime_switched.read().unwrap();
        let env_provider = if switched {
            None
        } else {
            std::env::var("PET_LLM_PROVIDER")
                .ok()
                .filter(|s| !s.trim().is_empty())
        };
        let env_model = if switched {
            None
        } else {
            std::env::var("PET_LLM_MODEL")
                .ok()
                .filter(|s| !s.trim().is_empty())
        };
        let env_reasoning = if switched {
            None
        } else {
            std::env::var("PET_LLM_REASONING")
                .ok()
                .filter(|s| !s.trim().is_empty())
        };

        let base_provider = env_provider.as_deref().unwrap_or(cfg.provider.as_str());
        let aux_norm = normalize_provider_alias(&cfg.aux_provider);
        let aux_is_ready = match aux_norm {
            "opencode-go" => resolve_opencode_api_key(cfg).is_some(),
            "grok-cli" => grok_token().is_ok(),
            "openai-compat" => resolve_openai_compat(cfg, None, None).is_some(),
            _ => false,
        };

        let selected_raw = if prefer_fast
            && normalize_provider_alias(base_provider) == "auto"
            && aux_norm != "auto"
            && aux_is_ready
        {
            cfg.aux_provider.as_str()
        } else {
            base_provider
        };
        let selected = normalize_provider_alias(selected_raw);

        let model_override = env_model.or_else(|| {
            if cfg.model.trim().is_empty() {
                None
            } else {
                Some(cfg.model.clone())
            }
        });
        let reasoning_override = env_reasoning.or_else(|| {
            if cfg.reasoning_effort.trim().is_empty() {
                None
            } else {
                Some(cfg.reasoning_effort.clone())
            }
        });

        match selected {
            "offline" => ResolvedProvider::Offline,
            "grok-cli" => ResolvedProvider::GrokCli {
                model: model_override.unwrap_or_else(|| {
                    if cfg.grok_model.is_empty() {
                        DEFAULT_GROK_MODEL.to_string()
                    } else {
                        cfg.grok_model.clone()
                    }
                }),
                reasoning_effort: Some(reasoning_override.unwrap_or_else(|| {
                    if cfg.grok_reasoning.is_empty() {
                        "low".to_string()
                    } else {
                        cfg.grok_reasoning.clone()
                    }
                })),
            },
            "opencode-go" => {
                let api_key = resolve_opencode_api_key(cfg).unwrap_or_default();
                ResolvedProvider::OpenCodeGo {
                    model: model_override.unwrap_or_else(|| {
                        if cfg.opencode_model.is_empty() {
                            DEFAULT_OPENCODE_MODEL.to_string()
                        } else {
                            cfg.opencode_model.clone()
                        }
                    }),
                    reasoning_effort: Some(reasoning_override.unwrap_or_else(|| {
                        if cfg.opencode_reasoning.is_empty() {
                            "none".to_string()
                        } else {
                            cfg.opencode_reasoning.clone()
                        }
                    })),
                    api_key,
                }
            }
            "ollama" => ResolvedProvider::OpenAiCompat {
                base_url: if cfg.base_url.is_empty() {
                    "http://127.0.0.1:11434/v1".to_string()
                } else {
                    cfg.base_url.clone()
                },
                api_key: "ollama".to_string(),
                model: model_override.unwrap_or_else(|| "llama3.2".to_string()),
                reasoning_effort: reasoning_override,
            },
            "openai" | "openai-compat" => {
                resolve_openai_compat(cfg, model_override, reasoning_override)
                    .unwrap_or(ResolvedProvider::Offline)
            }
            // "auto": if the user explicitly configured OpenAI-compatible credentials or a local
            // OpenAI-compatible gateway, honor it first (including when `prefer_fast` / `aux_provider == "auto"`).
            // Otherwise keep the existing OpenCode Go / Grok CLI / env-based OpenAI-compat priority.
            _ => {
                if has_explicit_openai_compat_config(cfg) {
                    if let Some(compat) = resolve_openai_compat(
                        cfg,
                        model_override.clone(),
                        reasoning_override.clone(),
                    ) {
                        return compat;
                    }
                }

                let opencode_key = resolve_opencode_api_key(cfg);
                let has_grok = grok_token().is_ok();

                if prefer_fast {
                    if let Some(key) = opencode_key {
                        return ResolvedProvider::OpenCodeGo {
                            model: if cfg.opencode_model.is_empty() {
                                DEFAULT_OPENCODE_MODEL.to_string()
                            } else {
                                cfg.opencode_model.clone()
                            },
                            reasoning_effort: Some(if cfg.opencode_reasoning.is_empty() {
                                "none".to_string()
                            } else {
                                cfg.opencode_reasoning.clone()
                            }),
                            api_key: key,
                        };
                    }
                }

                if has_grok && (!prefer_fast || opencode_key.is_none()) {
                    return ResolvedProvider::GrokCli {
                        model: model_override.unwrap_or_else(|| {
                            if cfg.grok_model.is_empty() {
                                DEFAULT_GROK_MODEL.to_string()
                            } else {
                                cfg.grok_model.clone()
                            }
                        }),
                        reasoning_effort: Some(reasoning_override.unwrap_or_else(|| {
                            if cfg.grok_reasoning.is_empty() {
                                "low".to_string()
                            } else {
                                cfg.grok_reasoning.clone()
                            }
                        })),
                    };
                }

                if let Some(key) = opencode_key {
                    return ResolvedProvider::OpenCodeGo {
                        model: model_override.unwrap_or_else(|| {
                            if cfg.opencode_model.is_empty() {
                                DEFAULT_OPENCODE_MODEL.to_string()
                            } else {
                                cfg.opencode_model.clone()
                            }
                        }),
                        reasoning_effort: Some(reasoning_override.unwrap_or_else(|| {
                            if cfg.opencode_reasoning.is_empty() {
                                "none".to_string()
                            } else {
                                cfg.opencode_reasoning.clone()
                            }
                        })),
                        api_key: key,
                    };
                }

                if let Some(compat) = resolve_openai_compat(cfg, model_override, reasoning_override)
                {
                    return compat;
                }

                ResolvedProvider::Offline
            }
        }
    }

    /// Executes a streaming chat completion over SSE (matching `chatcoc/crates/coc-llm`),
    /// returning `Ok(None)` when offline or unreachable so `BrainEngine` degrades gracefully.
    pub async fn complete(
        &self,
        messages: &[ChatMessage],
        prefer_fast: bool,
    ) -> Result<Option<LlmCompletion>> {
        self.complete_streaming(messages, prefer_fast, None).await
    }

    /// Resolves a fast non-thinking model (OpenAI-compat when active, OpenCode Go DeepSeek V4.1 Flash
    /// with `reasoning_effort: "none"`, or fast OpenAI-compat / Ollama) for summarizing live thinking
    /// into quick status whispers.
    pub fn resolve_fast_non_thinking_provider(&self) -> Option<ResolvedProvider> {
        let cfg = self.config.read().unwrap().clone();
        match self.resolve_provider(&cfg, true) {
            ResolvedProvider::OpenAiCompat {
                base_url,
                api_key,
                model,
                ..
            } => {
                return Some(ResolvedProvider::OpenAiCompat {
                    base_url,
                    api_key,
                    model,
                    reasoning_effort: None,
                });
            }
            ResolvedProvider::Offline if normalize_provider_alias(&cfg.provider) == "offline" => {
                return None;
            }
            _ => {}
        }
        if let Some(key) = resolve_opencode_api_key(&cfg) {
            return Some(ResolvedProvider::OpenCodeGo {
                model: if cfg.opencode_model.is_empty() {
                    DEFAULT_OPENCODE_MODEL.to_string()
                } else {
                    cfg.opencode_model.clone()
                },
                reasoning_effort: Some("none".to_string()),
                api_key: key,
            });
        }
        if let Some(ResolvedProvider::OpenAiCompat {
            base_url,
            api_key,
            model,
            ..
        }) = resolve_openai_compat(&cfg, None, None)
        {
            return Some(ResolvedProvider::OpenAiCompat {
                base_url,
                api_key,
                model,
                reasoning_effort: None,
            });
        }
        None
    }

    /// Resolves the fast provider used for System-1 closed-set JSON classification fallback.
    pub fn resolve_decision_llm_provider(&self) -> Option<ResolvedProvider> {
        let cfg = self.config.read().unwrap().clone();
        match self.resolve_provider(&cfg, true) {
            ResolvedProvider::OpenAiCompat {
                base_url,
                api_key,
                model,
                ..
            } => Some(ResolvedProvider::OpenAiCompat {
                base_url,
                api_key,
                model,
                reasoning_effort: None,
            }),
            ResolvedProvider::OpenCodeGo { model, api_key, .. } => {
                Some(ResolvedProvider::OpenCodeGo {
                    model,
                    reasoning_effort: Some("none".into()),
                    api_key,
                })
            }
            ResolvedProvider::GrokCli { model, .. } => Some(ResolvedProvider::GrokCli {
                model,
                reasoning_effort: Some("low".into()),
            }),
            ResolvedProvider::Offline => None,
        }
    }

    /// Returns `true` if any non-offline LLM provider resolves for fast turns.
    pub fn is_any_llm_ready(&self) -> bool {
        let cfg = self.config.read().unwrap().clone();
        !matches!(self.resolve_provider(&cfg, true), ResolvedProvider::Offline)
    }

    /// Normalized live web search mode: `"auto" | "headless" | "grok" | "off"`.
    pub fn web_search_mode(&self) -> String {
        let cfg = self.config.read().unwrap();
        normalize_web_search_mode(&cfg.web_search_mode).to_string()
    }

    /// Returns `true` when the built-in Headless Browser Search Skill is permitted (`mode != "off"`).
    pub fn is_headless_search_enabled(&self) -> bool {
        self.web_search_mode() != "off"
    }

    /// Executes a fast, low-token JSON completion against the active decision LLM provider,
    /// returning `Ok(None)` when offline, unreachable, or on timeout.
    pub async fn complete_fast_json(
        &self,
        messages: &[ChatMessage],
        max_tokens: u32,
        timeout: Duration,
    ) -> Result<Option<LlmCompletion>> {
        let Some(resolved) = self.resolve_decision_llm_provider() else {
            return Ok(None);
        };
        match tokio::time::timeout(
            timeout,
            self.complete_with_resolved_multimodal(
                resolved,
                messages,
                &[],
                None,
                max_tokens.clamp(64, 512),
                false,
            ),
        )
        .await
        {
            Ok(res) => res,
            Err(_) => {
                tracing::debug!(
                    timeout_ms = timeout.as_millis() as u64,
                    "complete_fast_json timed out"
                );
                Ok(None)
            }
        }
    }

    /// Calls the fast non-thinking model (`deepseek-v4.1-flash`, `reasoning_effort: "none"`)
    /// to summarize what the main model is currently thinking in <=20 Chinese characters,
    /// dramatically reducing perceived wait latency!
    pub async fn summarize_thinking_fast(
        &self,
        user_prompt: &str,
        thinking_snippet: Option<&str>,
    ) -> Option<String> {
        let fast = self.resolve_fast_non_thinking_provider()?;
        let prompt = match thinking_snippet.filter(|s| !s.trim().is_empty()) {
            Some(thought) => format!(
                "你是可爱桌面宠物「大肥鱼」。请把下面这段正在进行的思考浓缩成一句不超过18个字的中文进度提示，必须以「正在想」开头，口语自然可爱，不要加引号或解释：\n思考片段：{}",
                thought.chars().take(400).collect::<String>()
            ),
            None => format!(
                "你是可爱桌面宠物「大肥鱼」。主人刚问了：「{}」。主大脑正在深入思考，请用一句不超过18个字的中文俏皮提示告诉主人你此刻正在琢磨什么方向，必须以「正在想」开头，不要加引号或解释。",
                user_prompt.chars().take(160).collect::<String>()
            ),
        };
        let msgs = vec![ChatMessage {
            role: "user".to_string(),
            content: prompt,
        }];
        let res = tokio::time::timeout(
            Duration::from_secs(6),
            self.complete_with_resolved(fast, &msgs, None, 64),
        )
        .await
        .ok()?
        .ok()??;
        let cleaned = res
            .content
            .trim()
            .trim_matches(|c| matches!(c, '"' | '\'' | '「' | '」' | '“' | '”'))
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(28)
            .collect::<String>();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    }

    /// Returns `true` when Grok Build native search (`web_search` + `x_search`) is usable
    /// according to `provider` and `web_search_mode`:
    /// - `"offline"` provider -> `false`
    /// - `"off"` / `"headless"` mode -> `false`
    /// - `"grok"` mode -> `grok_token().is_ok()`
    /// - `"auto"` mode -> `grok_token().is_ok()` ONLY when Grok CLI is the resolved primary provider
    pub fn is_grok_search_available(&self) -> bool {
        let cfg = self.config.read().unwrap().clone();
        if normalize_provider_alias(&cfg.provider) == "offline" {
            return false;
        }
        match normalize_web_search_mode(&cfg.web_search_mode) {
            "off" | "headless" => false,
            "grok" => grok_token().is_ok(),
            _ => {
                grok_token().is_ok()
                    && matches!(
                        self.resolve_provider(&cfg, false),
                        ResolvedProvider::GrokCli { .. }
                    )
            }
        }
    }

    /// Autonomous background/follow-up research helper powered by Grok Responses API
    /// (`web_search` + `x_search`), so DaFeiYu can independently look up related materials and
    /// X (Twitter) community reactions whenever she spots something interesting while surfing or
    /// filling knowledge-graph holes.
    pub async fn research_with_grok_search(
        &self,
        system_prompt: &str,
        query_prompt: &str,
        max_tokens: u32,
    ) -> Result<Option<LlmCompletion>> {
        if !self.is_grok_search_available() {
            return Ok(None);
        }
        let cfg = self.config.read().unwrap().clone();
        let model = if cfg.grok_model.is_empty() {
            DEFAULT_GROK_MODEL.to_string()
        } else {
            cfg.grok_model.clone()
        };
        let reasoning = if cfg.grok_reasoning.is_empty() {
            "low".to_string()
        } else {
            cfg.grok_reasoning.clone()
        };
        let messages = vec![
            ChatMessage {
                role: "system".to_string(),
                content: system_prompt.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: query_prompt.to_string(),
            },
        ];
        self.complete_grok_responses(
            &model,
            Some(reasoning.as_str()),
            &messages,
            &[],
            None,
            max_tokens.clamp(256, 1024),
        )
        .await
    }

    /// Real-time SSE streaming completion forwarding every `TextDelta` & `ReasoningDelta` immediately,
    /// with automatic cross-provider failover (`opencode-go` <-> `grok-cli`) if one endpoint stalls or errors!
    pub async fn complete_streaming(
        &self,
        messages: &[ChatMessage],
        prefer_fast: bool,
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
    ) -> Result<Option<LlmCompletion>> {
        self.complete_streaming_with_search(messages, prefer_fast, false, chunk_tx)
            .await
    }

    /// Real-time SSE streaming completion with optional native Grok Build CLI server-side search
    /// (`web_search` + `x_search` via `cli-chat-proxy.grok.com/v1/responses`).
    pub async fn complete_streaming_with_search(
        &self,
        messages: &[ChatMessage],
        prefer_fast: bool,
        enable_grok_search: bool,
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
    ) -> Result<Option<LlmCompletion>> {
        let cfg = self.config.read().unwrap().clone();
        let primary = self.resolve_provider(&cfg, prefer_fast);
        let grok_search = enable_grok_search && self.is_grok_search_available();
        if let Ok(Some(comp)) = self
            .complete_with_resolved_multimodal(
                primary.clone(),
                messages,
                &[],
                chunk_tx.clone(),
                1024,
                grok_search,
            )
            .await
        {
            return Ok(Some(comp));
        }

        // Seamless automatic failover when the primary remote provider stalls or has a transient network error
        if normalize_provider_alias(&cfg.provider) != "offline" {
            let backup = match primary {
                ResolvedProvider::OpenCodeGo { .. } => {
                    if grok_token().is_ok() {
                        Some(ResolvedProvider::GrokCli {
                            model: if cfg.grok_model.is_empty() {
                                DEFAULT_GROK_MODEL.to_string()
                            } else {
                                cfg.grok_model.clone()
                            },
                            reasoning_effort: Some(if cfg.grok_reasoning.is_empty() {
                                "low".to_string()
                            } else {
                                cfg.grok_reasoning.clone()
                            }),
                        })
                    } else {
                        resolve_openai_compat(&cfg, None, None)
                    }
                }
                ResolvedProvider::GrokCli { .. } => resolve_opencode_api_key(&cfg)
                    .map(|api_key| ResolvedProvider::OpenCodeGo {
                        model: if cfg.opencode_model.is_empty() {
                            DEFAULT_OPENCODE_MODEL.to_string()
                        } else {
                            cfg.opencode_model.clone()
                        },
                        reasoning_effort: Some(if cfg.opencode_reasoning.is_empty() {
                            "none".to_string()
                        } else {
                            cfg.opencode_reasoning.clone()
                        }),
                        api_key,
                    })
                    .or_else(|| resolve_openai_compat(&cfg, None, None)),
                ResolvedProvider::OpenAiCompat { .. } => resolve_opencode_api_key(&cfg)
                    .map(|api_key| ResolvedProvider::OpenCodeGo {
                        model: if cfg.opencode_model.is_empty() {
                            DEFAULT_OPENCODE_MODEL.to_string()
                        } else {
                            cfg.opencode_model.clone()
                        },
                        reasoning_effort: Some(if cfg.opencode_reasoning.is_empty() {
                            "none".to_string()
                        } else {
                            cfg.opencode_reasoning.clone()
                        }),
                        api_key,
                    })
                    .or_else(|| {
                        grok_token().ok().map(|_| ResolvedProvider::GrokCli {
                            model: if cfg.grok_model.is_empty() {
                                DEFAULT_GROK_MODEL.to_string()
                            } else {
                                cfg.grok_model.clone()
                            },
                            reasoning_effort: Some(if cfg.grok_reasoning.is_empty() {
                                "low".to_string()
                            } else {
                                cfg.grok_reasoning.clone()
                            }),
                        })
                    }),
                ResolvedProvider::Offline => None,
            };

            if let Some(alt) = backup {
                tracing::warn!("Primary LLM stalled/failed; failing over seamlessly to backup provider");
                return self
                    .complete_with_resolved_multimodal(
                        alt,
                        messages,
                        &[],
                        chunk_tx,
                        1024,
                        grok_search,
                    )
                    .await;
            }
        }

        Ok(None)
    }

    /// Real-time SSE streaming completion supporting multimodal pasted images AND Grok Build native
    /// `web_search` + `x_search` (via `cli-chat-proxy.grok.com/v1/responses`):
    /// - Encodes local image files into base64 `image_url`/`input_image` parts and prefers native Vision (`grok-cli` / OpenAI-compat)
    /// - Automatically falls back to text + local Apple Neural Engine Vision OCR on text-only providers!
    pub async fn complete_streaming_multimodal(
        &self,
        messages: &[ChatMessage],
        user_image_paths: &[String],
        prefer_fast: bool,
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
    ) -> Result<Option<LlmCompletion>> {
        if user_image_paths.is_empty() {
            return self
                .complete_streaming_with_search(messages, prefer_fast, true, chunk_tx)
                .await;
        }
        let data_urls: Vec<String> = user_image_paths
            .iter()
            .take(3)
            .filter_map(|p| encode_image_file_as_data_url(p))
            .collect();
        if data_urls.is_empty() {
            return self
                .complete_streaming_with_search(messages, prefer_fast, true, chunk_tx)
                .await;
        }

        let cfg = self.config.read().unwrap().clone();
        let active_norm = normalize_provider_alias(&cfg.provider);
        if active_norm != "offline" {
            let primary = self.resolve_provider(&cfg, prefer_fast);

            // 1. Whenever primary resolves to OpenAI-compatible (explicit OR auto), try it FIRST with native multimodal `image_url`!
            if matches!(primary, ResolvedProvider::OpenAiCompat { .. }) {
                if let Ok(Some(comp)) = self
                    .complete_with_resolved_multimodal(
                        primary.clone(),
                        messages,
                        &data_urls,
                        chunk_tx.clone(),
                        1024,
                        false,
                    )
                    .await
                {
                    return Ok(Some(comp));
                }
            }

            // 2. Fallback to Grok Vision (`grok-4.7-build-fast`) when logged in — native multimodal!
            if grok_token().is_ok() {
                let vision_grok = ResolvedProvider::GrokCli {
                    model: if cfg.grok_model.is_empty() {
                        DEFAULT_GROK_MODEL.to_string()
                    } else {
                        cfg.grok_model.clone()
                    },
                    reasoning_effort: Some(if cfg.grok_reasoning.is_empty() {
                        "low".to_string()
                    } else {
                        cfg.grok_reasoning.clone()
                    }),
                };
                if let Ok(Some(comp)) = self
                    .complete_with_resolved_multimodal(
                        vision_grok,
                        messages,
                        &data_urls,
                        chunk_tx.clone(),
                        1024,
                        self.is_grok_search_available(),
                    )
                    .await
                {
                    return Ok(Some(comp));
                }
            }
        }

        // 3. Seamless fallback to active text provider (which already has local Vision OCR text embedded!)
        self.complete_streaming_with_search(messages, prefer_fast, true, chunk_tx)
            .await
    }

    async fn complete_with_resolved(
        &self,
        resolved: ResolvedProvider,
        messages: &[ChatMessage],
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
        max_tokens: u32,
    ) -> Result<Option<LlmCompletion>> {
        self.complete_with_resolved_multimodal(resolved, messages, &[], chunk_tx, max_tokens, false)
            .await
    }

    async fn complete_with_resolved_multimodal(
        &self,
        resolved: ResolvedProvider,
        messages: &[ChatMessage],
        last_user_image_urls: &[String],
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
        max_tokens: u32,
        enable_grok_search: bool,
    ) -> Result<Option<LlmCompletion>> {
        if enable_grok_search {
            if let ResolvedProvider::GrokCli {
                ref model,
                ref reasoning_effort,
            } = resolved
            {
                match self
                    .complete_grok_responses(
                        model,
                        reasoning_effort.as_deref(),
                        messages,
                        last_user_image_urls,
                        chunk_tx.clone(),
                        max_tokens,
                    )
                    .await
                {
                    Ok(Some(comp)) => return Ok(Some(comp)),
                    Ok(None) => {
                        tracing::warn!(
                            "Grok Responses API (/v1/responses) returned empty/error; falling back to /v1/chat/completions"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "Grok Responses API (/v1/responses) failed; falling back to /v1/chat/completions"
                        );
                    }
                }
            }
        }

        let (provider_tag, url, bearer, headers, model, reasoning_effort) = match resolved {
            ResolvedProvider::Offline => return Ok(None),
            ResolvedProvider::GrokCli {
                model,
                reasoning_effort,
            } => {
                let token = match grok_token() {
                    Ok(t) => t,
                    Err(e) => {
                        tracing::warn!(error = %e, "Grok CLI not logged in (run `grok login`)");
                        return Ok(None);
                    }
                };
                let mut hdrs = vec![
                    ("X-XAI-Token-Auth", "xai-grok-cli".to_string()),
                    ("x-grok-model-override", model.clone()),
                ];
                if let Some(ver) = grok_cli_version() {
                    hdrs.push(("x-grok-client-version", ver));
                }
                (
                    "grok-cli".to_string(),
                    GROK_PROXY_URL.to_string(),
                    token,
                    hdrs,
                    model,
                    reasoning_effort,
                )
            }
            ResolvedProvider::OpenCodeGo {
                model,
                reasoning_effort,
                api_key,
            } => {
                if api_key.trim().is_empty() {
                    tracing::warn!("OpenCode Go selected but OPENCODE_GO_API_KEY is unset");
                    return Ok(None);
                }
                let hdrs = vec![
                    ("User-Agent", "cyber-pet/0.1.0".to_string()),
                    ("x-opencode-session", opencode_session_id()),
                ];
                (
                    "opencode-go".to_string(),
                    format!("{OPENCODE_GO_BASE_URL}/chat/completions"),
                    api_key,
                    hdrs,
                    model,
                    reasoning_effort,
                )
            }
            ResolvedProvider::OpenAiCompat {
                base_url,
                api_key,
                model,
                reasoning_effort,
            } => {
                let hdrs = vec![("User-Agent", "cyber-pet/0.1.0".to_string())];
                let trimmed = base_url.trim_end_matches('/');
                let endpoint = if trimmed.ends_with("/chat/completions") {
                    trimmed.to_string()
                } else {
                    format!("{trimmed}/chat/completions")
                };
                (
                    "openai-compat".to_string(),
                    endpoint,
                    api_key,
                    hdrs,
                    model,
                    reasoning_effort,
                )
            }
        };

        // Build JSON messages payload (attaching OpenAI-compatible `image_url` parts on the final user message when present!)
        let messages_json: Vec<J> = if last_user_image_urls.is_empty() {
            messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.content }))
                .collect()
        } else {
            let last_user_idx = messages.iter().rposition(|m| m.role == "user");
            messages
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    if Some(i) == last_user_idx {
                        let mut parts: Vec<J> = vec![json!({
                            "type": "text",
                            "text": m.content
                        })];
                        for data_url in last_user_image_urls {
                            parts.push(json!({
                                "type": "image_url",
                                "image_url": { "url": data_url }
                            }));
                        }
                        json!({ "role": m.role, "content": parts })
                    } else {
                        json!({ "role": m.role, "content": m.content })
                    }
                })
                .collect()
        };

        // Note: intentionally omit `temperature` and `top_p` because Grok CLI proxy & OpenCode Go reject them!
        let mut body = json!({
            "model": model,
            "messages": messages_json,
            "stream": true,
            "max_tokens": max_tokens
        });
        if let Some(effort) = reasoning_effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "default")
        {
            body["reasoning_effort"] = json!(effort);
        }

        let started = Instant::now();
        let mut rb = self.http.post(&url).json(&body);
        if !bearer.is_empty() {
            rb = rb.bearer_auth(&bearer);
        }
        for (k, v) in headers {
            rb = rb.header(k, v);
        }

        let resp = match tokio::time::timeout(Duration::from_secs(18), rb.send()).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                tracing::warn!(provider = %provider_tag, error = %e, "LLM transport failed; failing over");
                return Ok(None);
            }
            Err(_) => {
                tracing::warn!(provider = %provider_tag, "LLM response headers timed out after 18s; failing over");
                return Ok(None);
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let err_snippet: String = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(240)
                .collect();
            if provider_tag == "grok-cli" && matches!(status.as_u16(), 401 | 403) {
                tracing::warn!("Grok CLI session expired ({status}); run `grok login` to renew");
            } else {
                tracing::warn!(provider = %provider_tag, status = %status, body = %err_snippet, "LLM HTTP error");
            }
            return Ok(None);
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();

        let mut text = String::new();
        let mut first_token_ms: Option<u64> = None;
        let mut tokens_used: u64 = 0;

        if content_type.contains("application/json") {
            let v: J = resp.json().await?;
            if let Some(c) = v.pointer("/choices/0/message/content").and_then(|x| x.as_str()) {
                text.push_str(c);
                if let Some(ref tx) = chunk_tx {
                    let _ = tx.send(LlmStreamChunk::TextDelta(c.to_string()));
                }
            }
            tokens_used = v
                .pointer("/usage/total_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or((text.len() / 3).max(64) as u64);
        } else {
            let mut stream = resp.bytes_stream();
            let mut buf: Vec<u8> = Vec::new();
            loop {
                let next_chunk =
                    match tokio::time::timeout(Duration::from_secs(25), stream.next()).await {
                        Ok(Some(res)) => res,
                        Ok(None) => break,
                        Err(_) => {
                            tracing::warn!(provider = %provider_tag, "SSE stream stalled for 25s; ending stream");
                            break;
                        }
                    };
                let chunk = match next_chunk {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(provider = %provider_tag, error = %e, "SSE stream error");
                        break;
                    }
                };
                buf.extend_from_slice(&chunk);
                while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=nl).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    let Some(data) = line.trim().strip_prefix("data:") else {
                        continue;
                    };
                    let data = data.trim();
                    if data == "[DONE]" {
                        continue;
                    }
                    let Ok(v) = serde_json::from_str::<J>(data) else {
                        continue;
                    };
                    if let Some(u) = v.pointer("/usage/total_tokens").and_then(|x| x.as_u64()) {
                        tokens_used = u;
                    }
                    let delta = &v["choices"][0]["delta"];
                    // Capture reasoning/thinking deltas from any reasoning-capable endpoint
                    if let Some(thought) = delta["reasoning_content"]
                        .as_str()
                        .or_else(|| delta["reasoning"].as_str())
                        .or_else(|| delta["thinking"].as_str())
                        .filter(|s| !s.is_empty())
                    {
                        if let Some(ref tx) = chunk_tx {
                            let _ = tx.send(LlmStreamChunk::ReasoningDelta(thought.to_string()));
                        }
                    }
                    if let Some(piece) = delta["content"].as_str().filter(|s| !s.is_empty()) {
                        if first_token_ms.is_none() {
                            first_token_ms = Some(started.elapsed().as_millis() as u64);
                        }
                        text.push_str(piece);
                        if let Some(ref tx) = chunk_tx {
                            let _ = tx.send(LlmStreamChunk::TextDelta(piece.to_string()));
                        }
                    }
                }
            }
            if tokens_used == 0 {
                tokens_used = (text.len() / 3).max(64) as u64;
            }
        }

        if text.trim().is_empty() {
            return Ok(None);
        }

        Ok(Some(LlmCompletion {
            content: text,
            tokens_used,
            provider_used: provider_tag,
            model_used: model,
            first_token_ms,
            total_ms: started.elapsed().as_millis() as u64,
        }))
    }

    /// Calls xAI Grok Build CLI's Responses API (`https://cli-chat-proxy.grok.com/v1/responses`)
    /// using `~/.grok/auth.json` + CLI headers, enabling native server-side `web_search` and `x_search`
    /// (mirroring `xai-org/grok-build`).
    async fn complete_grok_responses(
        &self,
        model: &str,
        reasoning_effort: Option<&str>,
        messages: &[ChatMessage],
        last_user_image_urls: &[String],
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
        max_tokens: u32,
    ) -> Result<Option<LlmCompletion>> {
        let token = match grok_token() {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %e, "Grok CLI not logged in (run `grok login`)");
                return Ok(None);
            }
        };

        let body = build_grok_responses_body(
            model,
            reasoning_effort,
            messages,
            last_user_image_urls,
            max_tokens.max(1024),
        );

        let started = Instant::now();
        let mut rb = self
            .http
            .post(GROK_RESPONSES_URL)
            .bearer_auth(&token)
            .header("X-XAI-Token-Auth", "xai-grok-cli")
            .header("x-grok-model-override", model)
            .json(&body);
        if let Some(ver) = grok_cli_version() {
            rb = rb.header("x-grok-client-version", ver);
        }

        let resp = match tokio::time::timeout(Duration::from_secs(24), rb.send()).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "Grok Responses API transport failed");
                return Ok(None);
            }
            Err(_) => {
                tracing::warn!("Grok Responses API headers timed out after 24s");
                return Ok(None);
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let err_snippet: String = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(240)
                .collect();
            if matches!(status.as_u16(), 401 | 403) {
                tracing::warn!("Grok CLI session expired ({status}); run `grok login` to renew");
            } else {
                tracing::warn!(status = %status, body = %err_snippet, "Grok Responses API HTTP error");
            }
            return Ok(None);
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();

        let mut text = String::new();
        let mut first_token_ms: Option<u64> = None;
        let mut tokens_used: u64 = 0;
        let mut used_web_search = false;
        let mut used_x_search = false;
        let mut last_status_label = String::new();

        if content_type.contains("application/json") {
            let v: J = resp.json().await?;
            let extracted = extract_responses_output_text(&v);
            if !extracted.is_empty() {
                text.push_str(&extracted);
                if let Some(ref tx) = chunk_tx {
                    let _ = tx.send(LlmStreamChunk::TextDelta(extracted));
                }
            }
            tokens_used = v
                .pointer("/usage/total_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or((text.len() / 3).max(64) as u64);
        } else {
            let mut stream = resp.bytes_stream();
            let mut buf: Vec<u8> = Vec::new();
            loop {
                let next_chunk =
                    match tokio::time::timeout(Duration::from_secs(32), stream.next()).await {
                        Ok(Some(res)) => res,
                        Ok(None) => break,
                        Err(_) => {
                            tracing::warn!("Grok Responses SSE stream stalled for 32s; ending stream");
                            break;
                        }
                    };
                let chunk = match next_chunk {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(error = %e, "Grok Responses SSE stream error");
                        break;
                    }
                };
                buf.extend_from_slice(&chunk);
                while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=nl).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    let Some(data) = line.trim().strip_prefix("data:") else {
                        continue;
                    };
                    let data = data.trim();
                    if data.is_empty() || data == "[DONE]" {
                        continue;
                    }
                    let Ok(v) = serde_json::from_str::<J>(data) else {
                        continue;
                    };
                    match parse_grok_responses_sse_event(&v) {
                        ResponsesSseAction::TextDelta(piece) => {
                            if first_token_ms.is_none() {
                                first_token_ms = Some(started.elapsed().as_millis() as u64);
                            }
                            text.push_str(&piece);
                            if let Some(ref tx) = chunk_tx {
                                let _ = tx.send(LlmStreamChunk::TextDelta(piece));
                            }
                        }
                        ResponsesSseAction::ReasoningDelta(thought) => {
                            if let Some(ref tx) = chunk_tx {
                                let _ = tx.send(LlmStreamChunk::ReasoningDelta(thought));
                            }
                        }
                        ResponsesSseAction::StatusHint { label, provider } => {
                            if provider == "grok-web-search" {
                                used_web_search = true;
                            } else if provider == "grok-x-search" {
                                used_x_search = true;
                            }
                            if label != last_status_label {
                                last_status_label = label.clone();
                                if let Some(ref tx) = chunk_tx {
                                    let _ = tx.send(LlmStreamChunk::StatusHint { label, provider });
                                }
                            }
                        }
                        ResponsesSseAction::Completed {
                            total_tokens,
                            fallback_text,
                        } => {
                            if let Some(u) = total_tokens {
                                tokens_used = u;
                            }
                            if text.is_empty() {
                                if let Some(fb) = fallback_text.filter(|s| !s.trim().is_empty()) {
                                    if first_token_ms.is_none() {
                                        first_token_ms =
                                            Some(started.elapsed().as_millis() as u64);
                                    }
                                    text.push_str(&fb);
                                    if let Some(ref tx) = chunk_tx {
                                        let _ = tx.send(LlmStreamChunk::TextDelta(fb));
                                    }
                                }
                            }
                        }
                        ResponsesSseAction::None => {}
                    }
                }
            }
            if tokens_used == 0 {
                tokens_used = (text.len() / 3).max(64) as u64;
            }
        }

        if text.trim().is_empty() {
            return Ok(None);
        }

        let provider_used = match (used_web_search, used_x_search) {
            (true, true) => "grok-cli+web+x",
            (true, false) => "grok-cli+web",
            (false, true) => "grok-cli+x",
            (false, false) => "grok-cli",
        }
        .to_string();

        Ok(Some(LlmCompletion {
            content: text,
            tokens_used,
            provider_used,
            model_used: model.to_string(),
            first_token_ms,
            total_ms: started.elapsed().as_millis() as u64,
        }))
    }
}

pub fn normalize_provider_alias(raw: &str) -> &str {
    match raw.trim().to_lowercase().as_str() {
        "grok" | "grok-cli" | "grok4.7" | "grok-4.7" => "grok-cli",
        "opencode" | "opencode-go" | "deepseek" | "deepseek-v4.1-flash" | "deepseek-flash" => {
            "opencode-go"
        }
        "openai" | "openai-compat" | "openai_compat" | "custom" | "jellytoken" | "compatible" => {
            "openai-compat"
        }
        "ollama" => "ollama",
        "offline" => "offline",
        _ => "auto",
    }
}

pub fn normalize_decision_backend(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "jev" | "typesafe" | "systemone" => "jev",
        "llm" | "active-llm" | "active_llm" | "model" => "llm",
        "heuristic" | "local" | "rules" | "off" => "heuristic",
        _ => "auto",
    }
}

pub fn normalize_web_search_mode(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "headless" | "browser" | "cdp" => "headless",
        "grok" | "grok-search" | "grok_search" => "grok",
        "off" | "none" | "disabled" => "off",
        _ => "auto",
    }
}

/// Returns `true` when the user explicitly configured OpenAI-compatible credentials
/// (`openai_api_key`) or a local OpenAI-compatible gateway (`127.0.0.1` / `localhost` / `[::1]`).
pub fn has_explicit_openai_compat_config(cfg: &LlmConfig) -> bool {
    if !cfg.openai_api_key.trim().is_empty() {
        return true;
    }
    let base = cfg.openai_base_url.trim();
    base.starts_with("http://127.0.0.1")
        || base.starts_with("http://localhost")
        || base.starts_with("http://[::1]")
}

/// Resolves OpenAI-compatible gateway settings from config (`openai_api_key`, `openai_base_url`,
/// `openai_model`, `openai_reasoning`), legacy `base_url`, env vars (`PET_LLM_API_KEY`,
/// `OPENAI_API_KEY`, `YUNWU_API_KEY`, `PET_LLM_BASE_URL`, `OPENAI_BASE_URL`), or `~/.pet/live/.env`.
/// Localhost endpoints (`http://127.0.0.1...` / `http://localhost...`) work even without an API key.
pub fn resolve_openai_compat(
    cfg: &LlmConfig,
    model_override: Option<String>,
    reasoning_override: Option<String>,
) -> Option<ResolvedProvider> {
    let base_url = if !cfg.openai_base_url.trim().is_empty() {
        cfg.openai_base_url.trim().to_string()
    } else if !cfg.base_url.trim().is_empty() {
        cfg.base_url.trim().to_string()
    } else if let Ok(b) = std::env::var("PET_LLM_BASE_URL").or_else(|_| std::env::var("OPENAI_BASE_URL")) {
        if !b.trim().is_empty() {
            b.trim().to_string()
        } else {
            "https://api.openai.com/v1".to_string()
        }
    } else if std::env::var("YUNWU_API_KEY").is_ok()
        && std::env::var("OPENAI_API_KEY").is_err()
        && std::env::var("PET_LLM_API_KEY").is_err()
    {
        "https://yunwu.ai/v1".to_string()
    } else {
        "https://api.openai.com/v1".to_string()
    };

    let api_key = resolve_openai_api_key(cfg).unwrap_or_default();
    let is_local_endpoint = base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("http://[::1]");

    if api_key.trim().is_empty() && !is_local_endpoint {
        return None;
    }

    let model = model_override
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let m = cfg.openai_model.trim();
            if m.is_empty() { None } else { Some(m.to_string()) }
        })
        .unwrap_or_else(|| "gpt-4o-mini".to_string());

    let reasoning_effort = reasoning_override
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "default")
        .or_else(|| {
            let r = cfg.openai_reasoning.trim();
            if r.is_empty() || r == "default" {
                None
            } else {
                Some(r.to_string())
            }
        });

    Some(ResolvedProvider::OpenAiCompat {
        base_url,
        api_key,
        model,
        reasoning_effort,
    })
}

/// Resolves OpenAI-compatible API key from `config.openai_api_key`, env vars, or `~/.pet/live/.env`.
pub fn resolve_openai_api_key(cfg: &LlmConfig) -> Option<String> {
    if !cfg.openai_api_key.trim().is_empty() {
        return Some(cfg.openai_api_key.trim().to_string());
    }
    for var in ["PET_LLM_API_KEY", "OPENAI_API_KEY", "YUNWU_API_KEY"] {
        if let Ok(k) = std::env::var(var) {
            if !k.trim().is_empty() {
                return Some(k.trim().to_string());
            }
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let dotenv_path = PathBuf::from(home).join(".pet/live/.env");
    if let Ok(content) = std::fs::read_to_string(dotenv_path) {
        for line in content.lines() {
            let trimmed = line.trim();
            for prefix in ["PET_LLM_API_KEY=", "OPENAI_API_KEY=", "YUNWU_API_KEY="] {
                if let Some(val) = trimmed.strip_prefix(prefix) {
                    let cleaned = val.trim().trim_matches('"').trim_matches('\'');
                    if !cleaned.is_empty() {
                        return Some(cleaned.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Reads the session token of the first signed-in account from `~/.grok/auth.json` (created by `grok login`).
pub fn grok_token() -> Result<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let path = PathBuf::from(home).join(".grok/auth.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| anyhow::anyhow!("missing ~/.grok/auth.json; run `grok login`"))?;
    let v: J = serde_json::from_str(&text)?;
    if let Some(tok) = v
        .as_object()
        .and_then(|m| m.values().find_map(|entry| entry["key"].as_str()))
    {
        if !tok.is_empty() {
            return Ok(tok.to_string());
        }
    }
    bail!("no active token found in ~/.grok/auth.json")
}

/// Probes the installed Grok CLI version required by `cli-chat-proxy.grok.com` (`x-grok-client-version`).
pub fn grok_cli_version() -> Option<String> {
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    VERSION
        .get_or_init(|| {
            let home = std::env::var("HOME").unwrap_or_default();
            let bin = [format!("{home}/.local/bin/grok"), "grok".to_string()]
                .into_iter()
                .find(|b| b == "grok" || std::path::Path::new(b).exists())?;
            let out = std::process::Command::new(bin).arg("--version").output().ok()?;
            // Example output: "grok 1.0.92 (b06756fd6256)"
            String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .nth(1)
                .map(str::to_string)
        })
        .clone()
}

/// Resolves OpenCode Go API key from `OPENCODE_GO_API_KEY` env var, `config.opencode_api_key`, or `~/.pet/live/.env`.
pub fn resolve_opencode_api_key(cfg: &LlmConfig) -> Option<String> {
    if let Ok(k) = std::env::var("OPENCODE_GO_API_KEY") {
        if !k.trim().is_empty() {
            return Some(k.trim().to_string());
        }
    }
    if !cfg.opencode_api_key.trim().is_empty() {
        return Some(cfg.opencode_api_key.trim().to_string());
    }
    // Optional convenience: read OPENCODE_GO_API_KEY from ~/.pet/live/.env if present
    let home = std::env::var("HOME").unwrap_or_default();
    let dotenv_path = PathBuf::from(home).join(".pet/live/.env");
    if let Ok(content) = std::fs::read_to_string(dotenv_path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(val) = trimmed.strip_prefix("OPENCODE_GO_API_KEY=") {
                let cleaned = val.trim().trim_matches('"').trim_matches('\'');
                if !cleaned.is_empty() {
                    return Some(cleaned.to_string());
                }
            }
        }
    }
    None
}

fn opencode_session_id() -> String {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("cyber-pet-{now}-{}", std::process::id())
    })
    .clone()
}

fn encode_image_file_as_data_url(path: &str) -> Option<String> {
    let p = std::path::Path::new(path);
    let bytes = std::fs::read(p).ok()?;
    // Guard against multi-dozen-MB raw files stalling HTTP upload (Swift normalizes to <=1600px PNG)
    if bytes.is_empty() || bytes.len() > 6 * 1024 * 1024 {
        return None;
    }
    let mime = match p
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "image/png",
    };
    Some(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ResponsesSseAction {
    TextDelta(String),
    ReasoningDelta(String),
    StatusHint { label: String, provider: String },
    Completed {
        total_tokens: Option<u64>,
        fallback_text: Option<String>,
    },
    None,
}

/// Builds the xAI Responses API request body matching `xai-org/grok-build`'s `WebSearchClient`,
/// enabling both native server-side `web_search` and `x_search` tools plus multimodal `input_image`.
pub fn build_grok_responses_body(
    model: &str,
    reasoning_effort: Option<&str>,
    messages: &[ChatMessage],
    last_user_image_urls: &[String],
    max_output_tokens: u32,
) -> J {
    let input_json: Vec<J> = if last_user_image_urls.is_empty() {
        messages
            .iter()
            .map(|m| json!({ "role": m.role, "content": m.content }))
            .collect()
    } else {
        let last_user_idx = messages.iter().rposition(|m| m.role == "user");
        messages
            .iter()
            .enumerate()
            .map(|(i, m)| {
                if Some(i) == last_user_idx {
                    let mut parts: Vec<J> = vec![json!({
                        "type": "input_text",
                        "text": m.content
                    })];
                    for data_url in last_user_image_urls {
                        parts.push(json!({
                            "type": "input_image",
                            "image_url": data_url
                        }));
                    }
                    json!({ "role": m.role, "content": parts })
                } else {
                    json!({ "role": m.role, "content": m.content })
                }
            })
            .collect()
    };

    let mut body = json!({
        "model": model,
        "input": input_json,
        "tools": [
            { "type": "web_search" },
            { "type": "x_search" }
        ],
        "stream": true,
        "store": false,
        "max_output_tokens": max_output_tokens
    });

    if let Some(effort) = reasoning_effort
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default")
    {
        body["reasoning"] = json!({ "effort": effort });
    }

    body
}

pub(crate) fn parse_grok_responses_sse_event(v: &J) -> ResponsesSseAction {
    let Some(ev_type) = v.get("type").and_then(|x| x.as_str()) else {
        return ResponsesSseAction::None;
    };
    match ev_type {
        "response.output_text.delta" => {
            if let Some(delta) = v.get("delta").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                return ResponsesSseAction::TextDelta(delta.to_string());
            }
            ResponsesSseAction::None
        }
        "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
            if let Some(delta) = v.get("delta").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                return ResponsesSseAction::ReasoningDelta(delta.to_string());
            }
            ResponsesSseAction::None
        }
        "response.web_search_call.in_progress" | "response.web_search_call.searching" => {
            ResponsesSseAction::StatusHint {
                label: "正在全网实时检索…".to_string(),
                provider: "grok-web-search".to_string(),
            }
        }
        "response.output_item.added" => {
            let item_type = v.pointer("/item/type").and_then(|x| x.as_str()).unwrap_or("");
            if item_type == "web_search_call" {
                return ResponsesSseAction::StatusHint {
                    label: "正在全网实时检索…".to_string(),
                    provider: "grok-web-search".to_string(),
                };
            }
            if item_type == "custom_tool_call" {
                let name = v.pointer("/item/name").and_then(|x| x.as_str()).unwrap_or("");
                if name.starts_with("x_") {
                    return ResponsesSseAction::StatusHint {
                        label: "正在检索 X 实时动态…".to_string(),
                        provider: "grok-x-search".to_string(),
                    };
                }
            }
            ResponsesSseAction::None
        }
        "response.custom_tool_call_input.done" => {
            let input_str = v.get("input").and_then(|x| x.as_str()).unwrap_or("");
            let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("");
            let is_x_call = name.starts_with("x_")
                || v.get("item_id")
                    .and_then(|x| x.as_str())
                    .is_some_and(|id| id.starts_with("ctc_"));
            if is_x_call && !input_str.is_empty() {
                if let Ok(parsed) = serde_json::from_str::<J>(input_str) {
                    if let Some(q) = parsed
                        .get("query")
                        .and_then(|x| x.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let preview: String = q.chars().take(18).collect();
                        return ResponsesSseAction::StatusHint {
                            label: format!("正在 X 上搜「{preview}」…"),
                            provider: "grok-x-search".to_string(),
                        };
                    }
                }
            }
            ResponsesSseAction::None
        }
        "response.completed" => {
            let resp = v.get("response").unwrap_or(v);
            let total_tokens = resp.pointer("/usage/total_tokens").and_then(|x| x.as_u64());
            let fb = extract_responses_output_text(resp);
            ResponsesSseAction::Completed {
                total_tokens,
                fallback_text: if fb.is_empty() { None } else { Some(fb) },
            }
        }
        _ => ResponsesSseAction::None,
    }
}

pub(crate) fn extract_responses_output_text(resp: &J) -> String {
    let mut out = String::new();
    let Some(items) = resp.get("output").and_then(|x| x.as_array()) else {
        return out;
    };
    for item in items {
        if item.get("type").and_then(|x| x.as_str()) != Some("message") {
            continue;
        }
        if let Some(parts) = item.get("content").and_then(|x| x.as_array()) {
            for part in parts {
                if part.get("type").and_then(|x| x.as_str()) == Some("output_text") {
                    if let Some(t) = part.get("text").and_then(|x| x.as_str()) {
                        out.push_str(t);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grok_responses_body_includes_web_and_x_search_and_images() {
        let msgs = vec![
            ChatMessage {
                role: "system".into(),
                content: "sys".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "帮我查一下 X".into(),
            },
        ];
        let body = build_grok_responses_body(
            "grok-4.7-build-fast",
            Some("low"),
            &msgs,
            &["data:image/png;base64,AAAA".to_string()],
            1024,
        );
        assert_eq!(body["model"], "grok-4.7-build-fast");
        assert_eq!(body["stream"], true);
        assert_eq!(body["store"], false);
        assert_eq!(body["reasoning"]["effort"], "low");
        let tools = body["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["type"], "web_search");
        assert_eq!(tools[1]["type"], "x_search");
        assert_eq!(body["input"][1]["content"][0]["type"], "input_text");
        assert_eq!(body["input"][1]["content"][1]["type"], "input_image");
        assert_eq!(
            body["input"][1]["content"][1]["image_url"],
            "data:image/png;base64,AAAA"
        );
    }

    #[test]
    fn grok_responses_sse_parser_handles_search_and_deltas() {
        let ws = json!({ "type": "response.web_search_call.searching" });
        assert_eq!(
            parse_grok_responses_sse_event(&ws),
            ResponsesSseAction::StatusHint {
                label: "正在全网实时检索…".into(),
                provider: "grok-web-search".into(),
            }
        );

        let xs = json!({
            "type": "response.output_item.added",
            "item": { "type": "custom_tool_call", "name": "x_keyword_search" }
        });
        assert_eq!(
            parse_grok_responses_sse_event(&xs),
            ResponsesSseAction::StatusHint {
                label: "正在检索 X 实时动态…".into(),
                provider: "grok-x-search".into(),
            }
        );

        let xq = json!({
            "type": "response.custom_tool_call_input.done",
            "item_id": "ctc_123",
            "input": "{\"query\":\"from:elonmusk\",\"limit\":\"5\"}"
        });
        assert_eq!(
            parse_grok_responses_sse_event(&xq),
            ResponsesSseAction::StatusHint {
                label: "正在 X 上搜「from:elonmusk」…".into(),
                provider: "grok-x-search".into(),
            }
        );

        let td = json!({ "type": "response.output_text.delta", "delta": "最新推文是" });
        assert_eq!(
            parse_grok_responses_sse_event(&td),
            ResponsesSseAction::TextDelta("最新推文是".into())
        );

        let done = json!({
            "type": "response.completed",
            "response": {
                "usage": { "total_tokens": 420 },
                "output": [{
                    "type": "message",
                    "content": [{ "type": "output_text", "text": "完成啦" }]
                }]
            }
        });
        assert_eq!(
            parse_grok_responses_sse_event(&done),
            ResponsesSseAction::Completed {
                total_tokens: Some(420),
                fallback_text: Some("完成啦".into()),
            }
        );
    }

    #[test]
    fn grok_search_respects_offline_provider() {
        let mut cfg = LlmConfig::default();
        cfg.provider = "offline".to_string();
        let client = LlmClient::new(cfg);
        assert!(!client.is_grok_search_available());
    }

    #[test]
    fn explicit_openai_api_key_wins_in_auto_mode() {
        let mut cfg = LlmConfig::default();
        cfg.provider = "auto".to_string();
        cfg.aux_provider = "auto".to_string();
        cfg.opencode_api_key = "test-opencode-key".to_string();
        cfg.openai_base_url = "https://gateway.example.com/v1".to_string();
        cfg.openai_api_key = "sk-explicit-compat".to_string();
        cfg.openai_model = "gpt-4o-mini".to_string();
        cfg.openai_reasoning = "medium".to_string();

        assert!(has_explicit_openai_compat_config(&cfg));

        let client = LlmClient::new(cfg.clone());
        client.reload_config(cfg.clone());

        // Primary and fast turns both stay on OpenAI-compatible when aux_provider == "auto"
        assert_eq!(
            client.resolve_provider(&cfg, false),
            ResolvedProvider::OpenAiCompat {
                base_url: "https://gateway.example.com/v1".to_string(),
                api_key: "sk-explicit-compat".to_string(),
                model: "gpt-4o-mini".to_string(),
                reasoning_effort: Some("medium".to_string()),
            }
        );
        assert_eq!(
            client.resolve_provider(&cfg, true),
            ResolvedProvider::OpenAiCompat {
                base_url: "https://gateway.example.com/v1".to_string(),
                api_key: "sk-explicit-compat".to_string(),
                model: "gpt-4o-mini".to_string(),
                reasoning_effort: Some("medium".to_string()),
            }
        );
        assert_eq!(
            client.resolve_fast_non_thinking_provider(),
            Some(ResolvedProvider::OpenAiCompat {
                base_url: "https://gateway.example.com/v1".to_string(),
                api_key: "sk-explicit-compat".to_string(),
                model: "gpt-4o-mini".to_string(),
                reasoning_effort: None,
            })
        );
        assert_eq!(
            client.resolve_decision_llm_provider(),
            Some(ResolvedProvider::OpenAiCompat {
                base_url: "https://gateway.example.com/v1".to_string(),
                api_key: "sk-explicit-compat".to_string(),
                model: "gpt-4o-mini".to_string(),
                reasoning_effort: None,
            })
        );
        assert!(client.is_any_llm_ready());

        // Readiness reflects decision_backend and web_search_mode
        let r = client.readiness();
        assert!(r.active_provider.contains("openai-compat (gpt-4o-mini)"));
        assert_eq!(r.decision_backend, "auto");
        assert_eq!(r.web_search_mode, "auto");

        // Localhost OpenAI-compat URL without API key also counts as explicit
        let mut local_cfg = LlmConfig::default();
        local_cfg.provider = "auto".to_string();
        local_cfg.openai_base_url = "http://127.0.0.1:11434/v1".to_string();
        local_cfg.openai_model = "qwen2.5".to_string();
        assert!(has_explicit_openai_compat_config(&local_cfg));
        let local_client = LlmClient::new(local_cfg.clone());
        local_client.reload_config(local_cfg.clone());
        assert!(matches!(
            local_client.resolve_provider(&local_cfg, false),
            ResolvedProvider::OpenAiCompat { ref base_url, .. } if base_url == "http://127.0.0.1:11434/v1"
        ));
    }

    #[test]
    fn web_search_mode_headless_and_off_disable_grok_search() {
        let mut cfg = LlmConfig::default();
        cfg.provider = "grok-cli".to_string();
        cfg.web_search_mode = "headless".to_string();
        let client = LlmClient::new(cfg.clone());
        client.reload_config(cfg);
        assert_eq!(client.web_search_mode(), "headless");
        assert!(client.is_headless_search_enabled());
        assert!(!client.is_grok_search_available());

        let mut off_cfg = LlmConfig::default();
        off_cfg.provider = "grok-cli".to_string();
        off_cfg.web_search_mode = "off".to_string();
        client.reload_config(off_cfg);
        assert_eq!(client.web_search_mode(), "off");
        assert!(!client.is_headless_search_enabled());
        assert!(!client.is_grok_search_available());
    }

    #[test]
    fn openai_compat_primary_disables_implicit_grok_search_in_auto_mode() {
        // Explicit openai-compat provider with web_search_mode = "auto"
        let mut cfg = LlmConfig::default();
        cfg.provider = "openai-compat".to_string();
        cfg.openai_api_key = "sk-test-123".to_string();
        cfg.web_search_mode = "auto".to_string();
        let client = LlmClient::new(cfg.clone());
        client.reload_config(cfg);
        assert!(!client.is_grok_search_available());
        assert!(client.is_headless_search_enabled());

        // Auto provider resolving to explicit openai-compat with web_search_mode = "auto"
        let mut auto_cfg = LlmConfig::default();
        auto_cfg.provider = "auto".to_string();
        auto_cfg.openai_api_key = "sk-test-456".to_string();
        auto_cfg.web_search_mode = "auto".to_string();
        client.reload_config(auto_cfg);
        assert!(!client.is_grok_search_available());
        assert!(client.is_headless_search_enabled());
    }

    #[tokio::test]
    async fn complete_fast_json_works_against_mock_local_server() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = vec![0u8; 8192];
                let n = sock.read(&mut req_buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                assert!(req.contains("/v1/chat/completions"));
                assert!(!req.contains("\"reasoning_effort\""));

                let payload = json!({
                    "choices": [{
                        "message": {
                            "content": "{\"ok\":true,\"label\":\"fast\"}"
                        }
                    }],
                    "usage": { "total_tokens": 27 }
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let mut cfg = LlmConfig::default();
        cfg.provider = "auto".to_string();
        cfg.openai_base_url = format!("http://127.0.0.1:{port}/v1");
        cfg.openai_model = "local-classifier".to_string();
        cfg.openai_reasoning = "high".to_string(); // should be stripped by resolve_decision_llm_provider
        let client = LlmClient::new(cfg.clone());
        client.reload_config(cfg);

        let comp = client
            .complete_fast_json(
                &[ChatMessage {
                    role: "user".to_string(),
                    content: "return json".to_string(),
                }],
                128,
                Duration::from_secs(3),
            )
            .await
            .expect("complete_fast_json result")
            .expect("some completion");

        assert_eq!(comp.content, "{\"ok\":true,\"label\":\"fast\"}");
        assert_eq!(comp.tokens_used, 27);
        assert_eq!(comp.provider_used, "openai-compat");
        server.await.unwrap();
    }
}
