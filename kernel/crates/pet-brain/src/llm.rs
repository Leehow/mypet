use anyhow::{bail, Result};
use futures_util::StreamExt;
use pet_spine::LlmConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

pub const GROK_PROXY_URL: &str = "https://cli-chat-proxy.grok.com/v1/chat/completions";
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
    pub jev_ready: bool,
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
            jev_ready,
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
            _ => false,
        };

        let selected_raw = if prefer_fast
            && normalize_provider_alias(base_provider) != "offline"
            && cfg.aux_provider != "auto"
            && !cfg.aux_provider.is_empty()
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
                let key = std::env::var("PET_LLM_API_KEY")
                    .or_else(|_| std::env::var("OPENAI_API_KEY"))
                    .or_else(|_| std::env::var("YUNWU_API_KEY"))
                    .unwrap_or_default();
                let base = if !cfg.base_url.is_empty() {
                    cfg.base_url.clone()
                } else if let Ok(b) = std::env::var("PET_LLM_BASE_URL") {
                    b
                } else if std::env::var("YUNWU_API_KEY").is_ok()
                    && std::env::var("OPENAI_API_KEY").is_err()
                {
                    "https://yunwu.ai/v1".to_string()
                } else {
                    "https://api.openai.com/v1".to_string()
                };
                if key.trim().is_empty() {
                    ResolvedProvider::Offline
                } else {
                    ResolvedProvider::OpenAiCompat {
                        base_url: base,
                        api_key: key,
                        model: model_override.unwrap_or_else(|| "gpt-4o-mini".to_string()),
                        reasoning_effort: reasoning_override,
                    }
                }
            }
            // "auto": prefer OpenCode Go DeepSeek V4.1 Flash for fast/low-stamina turns,
            // Grok 4.7 via ~/.grok/auth.json for deep reasoning, then OpenAI-compat / Yunwu.
            _ => {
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

                if let Ok(key) = std::env::var("PET_LLM_API_KEY")
                    .or_else(|_| std::env::var("OPENAI_API_KEY"))
                    .or_else(|_| std::env::var("YUNWU_API_KEY"))
                {
                    if !key.trim().is_empty() {
                        let base = if !cfg.base_url.is_empty() {
                            cfg.base_url.clone()
                        } else if std::env::var("OPENAI_API_KEY").is_err()
                            && std::env::var("PET_LLM_API_KEY").is_err()
                            && std::env::var("YUNWU_API_KEY").is_ok()
                        {
                            "https://yunwu.ai/v1".to_string()
                        } else {
                            "https://api.openai.com/v1".to_string()
                        };
                        return ResolvedProvider::OpenAiCompat {
                            base_url: base,
                            api_key: key,
                            model: model_override.unwrap_or_else(|| "gpt-4o-mini".to_string()),
                            reasoning_effort: reasoning_override,
                        };
                    }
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

    /// Resolves a fast non-thinking model (OpenCode Go DeepSeek V4.1 Flash with `reasoning_effort: "none"`,
    /// or fast OpenAI-compat / Ollama) for summarizing live thinking into quick status whispers.
    pub fn resolve_fast_non_thinking_provider(&self) -> Option<ResolvedProvider> {
        let cfg = self.config.read().unwrap().clone();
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
        if let Ok(key) = std::env::var("PET_LLM_API_KEY")
            .or_else(|_| std::env::var("OPENAI_API_KEY"))
            .or_else(|_| std::env::var("YUNWU_API_KEY"))
        {
            if !key.trim().is_empty() {
                let base = if !cfg.base_url.is_empty() {
                    cfg.base_url.clone()
                } else if std::env::var("OPENAI_API_KEY").is_err()
                    && std::env::var("PET_LLM_API_KEY").is_err()
                    && std::env::var("YUNWU_API_KEY").is_ok()
                {
                    "https://yunwu.ai/v1".to_string()
                } else {
                    "https://api.openai.com/v1".to_string()
                };
                return Some(ResolvedProvider::OpenAiCompat {
                    base_url: base,
                    api_key: key,
                    model: "gpt-4o-mini".to_string(),
                    reasoning_effort: None,
                });
            }
        }
        None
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

    /// Real-time SSE streaming completion forwarding every `TextDelta` & `ReasoningDelta` immediately,
    /// with automatic cross-provider failover (`opencode-go` <-> `grok-cli`) if one endpoint stalls or errors!
    pub async fn complete_streaming(
        &self,
        messages: &[ChatMessage],
        prefer_fast: bool,
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
    ) -> Result<Option<LlmCompletion>> {
        let cfg = self.config.read().unwrap().clone();
        let primary = self.resolve_provider(&cfg, prefer_fast);
        if let Ok(Some(comp)) = self
            .complete_with_resolved(primary.clone(), messages, chunk_tx.clone(), 1024)
            .await
        {
            return Ok(Some(comp));
        }

        // Seamless automatic failover when the primary remote provider stalls or has a transient network error
        if normalize_provider_alias(&cfg.provider) != "offline" {
            let backup = match primary {
                ResolvedProvider::OpenCodeGo { .. } if grok_token().is_ok() => {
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
                }
                ResolvedProvider::GrokCli { .. } => {
                    resolve_opencode_api_key(&cfg).map(|api_key| ResolvedProvider::OpenCodeGo {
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
                }
                _ => None,
            };

            if let Some(alt) = backup {
                tracing::warn!("Primary LLM stalled/failed; failing over seamlessly to backup provider");
                return self
                    .complete_with_resolved(alt, messages, chunk_tx, 1024)
                    .await;
            }
        }

        Ok(None)
    }

    /// Real-time SSE streaming completion supporting multimodal pasted images:
    /// - Encodes local image files into base64 `image_url` parts and prefers native Vision (`grok-cli` / OpenAI-compat)
    /// - Automatically falls back to text + local Apple Neural Engine Vision OCR on text-only providers!
    pub async fn complete_streaming_multimodal(
        &self,
        messages: &[ChatMessage],
        user_image_paths: &[String],
        prefer_fast: bool,
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
    ) -> Result<Option<LlmCompletion>> {
        if user_image_paths.is_empty() {
            return self.complete_streaming(messages, prefer_fast, chunk_tx).await;
        }
        let data_urls: Vec<String> = user_image_paths
            .iter()
            .take(3)
            .filter_map(|p| encode_image_file_as_data_url(p))
            .collect();
        if data_urls.is_empty() {
            return self.complete_streaming(messages, prefer_fast, chunk_tx).await;
        }

        let cfg = self.config.read().unwrap().clone();
        if normalize_provider_alias(&cfg.provider) != "offline" {
            // 1. Prefer Grok Vision (`grok-4.7-build-fast`) when logged in — native multimodal image understanding!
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
                    )
                    .await
                {
                    return Ok(Some(comp));
                }
            }

            // 2. If configured with a custom OpenAI-compatible multimodal gateway, try it with image_url too
            let primary = self.resolve_provider(&cfg, prefer_fast);
            if matches!(primary, ResolvedProvider::OpenAiCompat { .. }) {
                if let Ok(Some(comp)) = self
                    .complete_with_resolved_multimodal(
                        primary,
                        messages,
                        &data_urls,
                        chunk_tx.clone(),
                        1024,
                    )
                    .await
                {
                    return Ok(Some(comp));
                }
            }
        }

        // 3. Seamless fallback to active text provider (which already has local Vision OCR text embedded!)
        self.complete_streaming(messages, prefer_fast, chunk_tx).await
    }

    async fn complete_with_resolved(
        &self,
        resolved: ResolvedProvider,
        messages: &[ChatMessage],
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
        max_tokens: u32,
    ) -> Result<Option<LlmCompletion>> {
        self.complete_with_resolved_multimodal(resolved, messages, &[], chunk_tx, max_tokens)
            .await
    }

    async fn complete_with_resolved_multimodal(
        &self,
        resolved: ResolvedProvider,
        messages: &[ChatMessage],
        last_user_image_urls: &[String],
        chunk_tx: Option<tokio::sync::mpsc::UnboundedSender<LlmStreamChunk>>,
        max_tokens: u32,
    ) -> Result<Option<LlmCompletion>> {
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
                (
                    "openai-compat".to_string(),
                    format!("{}/chat/completions", base_url.trim_end_matches('/')),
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
        if let Some(effort) = reasoning_effort.as_deref().filter(|s| !s.is_empty()) {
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
}

pub fn normalize_provider_alias(raw: &str) -> &str {
    match raw.trim().to_lowercase().as_str() {
        "grok" | "grok-cli" | "grok4.7" | "grok-4.7" => "grok-cli",
        "opencode" | "opencode-go" | "deepseek" | "deepseek-v4.1-flash" | "deepseek-flash" => {
            "opencode-go"
        }
        "openai" | "openai-compat" => "openai-compat",
        "ollama" => "ollama",
        "offline" => "offline",
        _ => "auto",
    }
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
