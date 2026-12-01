//! Decoupled Headless Browser Web Search Pipeline:
//! `Query Formulation (LLM / deterministic)`
//!   -> `SilentHeadlessBrowser::search_web` (open search engines)
//!   -> `DecisionEngine (Jev / LLM / Heuristic)` candidate screening
//!   -> Parallel isolated-tab CDP deep reading (`navigate_and_extract`)
//!   -> Fetched-page wall/CAPTCHA admission screening (`screen_fetched_pages`)
//!   -> Grounded context pack & optional LLM synthesis.

use crate::jev::{DecisionSource, JevClient, PageForScreening, SearchCandidateForScreening};
use crate::llm::{ChatMessage, LlmClient, LlmCompletion};
use anyhow::Result;
use futures_util::future::join_all;
use pet_limbs::{
    PageDigest, SearchEngine, SearchResultItem, SilentHeadlessBrowser, WebSearchResponse,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

const MAX_QUERY_CHARS: usize = 90;
const MAX_SERP_CANDIDATES: usize = 10;
const MAX_PICKED_SOURCES: usize = 3;
const MAX_SOURCE_EXCERPT_CHARS: usize = 1100;
const RICH_API_SNIPPET_MIN_CHARS: usize = 320;
const QUERY_PLAN_TIMEOUT: Duration = Duration::from_secs(5);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(18);
const DEEP_READ_TIMEOUT: Duration = Duration::from_secs(9);
const PAGE_ADMISSION_MIN_SCORE: f64 = 0.35;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VerifiedWebSource {
    pub title: String,
    pub url: String,
    pub domain: String,
    pub excerpt: String,
    pub relevance: f64,
    pub deep_read: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroundedWebSearchResult {
    pub query: String,
    pub engine_used: String,
    pub filter_source: String,
    pub sources: Vec<VerifiedWebSource>,
    pub context_block: String,
    pub compact_summary: String,
    pub total_ms: u64,
}

pub struct WebSearchPipeline {
    browser: Arc<SilentHeadlessBrowser>,
    llm: Arc<LlmClient>,
    jev: Arc<JevClient>,
}

enum BrowserSearchOutcome {
    Cancelled,
    Empty,
    Found(WebSearchResponse),
}

impl WebSearchPipeline {
    pub fn new(
        browser: Arc<SilentHeadlessBrowser>,
        llm: Arc<LlmClient>,
        jev: Arc<JevClient>,
    ) -> Self {
        Self { browser, llm, jev }
    }

    /// Executes the full headless search + DecisionEngine screening + parallel CDP deep-read
    /// + fetched-page admission pipeline, returning a grounded context block ready for LLM synthesis.
    pub async fn search_and_ground(
        &self,
        user_prompt: &str,
        engine_hint: SearchEngine,
        status_tx: Option<UnboundedSender<(String, String)>>,
        cancel: Option<CancellationToken>,
    ) -> Result<Option<GroundedWebSearchResult>> {
        let started = Instant::now();

        if is_cancelled(&cancel) {
            return Ok(None);
        }

        // 1. Query Formulation (LLM JSON helper + deterministic fallback)
        let (query, chosen_engine) = self
            .formulate_search_query(user_prompt, engine_hint, &cancel)
            .await;
        if query.trim().is_empty() {
            return Ok(None);
        }

        // 2. Check cancellation before any network work
        if is_cancelled(&cancel) {
            return Ok(None);
        }

        // 3. Candidate Retrieval via Silent Headless Browser / Open Search Engines
        let preview = truncate_chars(&query, 28);
        emit_status(
            &status_tx,
            format!("🌐 无头浏览器正在搜索「{preview}」…"),
            "headless-web-search",
        );

        let mut resp = match self
            .run_browser_search(&query, copy_engine(&chosen_engine), &cancel)
            .await
        {
            BrowserSearchOutcome::Cancelled => return Ok(None),
            BrowserSearchOutcome::Found(r) => Some(r),
            BrowserSearchOutcome::Empty => None,
        };

        // Retry once with SearchEngine::Auto if a specialized engine yielded no results
        if resp.as_ref().is_none_or(|r| r.results.is_empty())
            && !matches!(chosen_engine, SearchEngine::Auto)
        {
            if is_cancelled(&cancel) {
                return Ok(None);
            }
            tracing::debug!(
                query = %query,
                "specialized search engine returned empty; retrying with SearchEngine::Auto"
            );
            resp = match self
                .run_browser_search(&query, SearchEngine::Auto, &cancel)
                .await
            {
                BrowserSearchOutcome::Cancelled => return Ok(None),
                BrowserSearchOutcome::Found(r) => Some(r),
                BrowserSearchOutcome::Empty => None,
            };
        }

        let Some(resp) = resp.filter(|r| !r.results.is_empty()) else {
            return Ok(None);
        };

        if is_cancelled(&cancel) {
            return Ok(None);
        }

        // 4. Candidate Selection & Filtering (DecisionEngine: Jev / LLM JSON / Local Heuristic)
        match self.jev.effective_backend() {
            "jev" => emit_status(
                &status_tx,
                "⚡ Jev 正在极速筛选最靠谱的搜索结果…",
                "jev-filter",
            ),
            "llm" => emit_status(
                &status_tx,
                "🧠 正在用模型筛选最相关的搜索结果…",
                "llm-filter",
            ),
            _ => emit_status(
                &status_tx,
                "🔎 正在筛选最相关的搜索结果…",
                "decision-filter",
            ),
        }

        let candidates: Vec<SearchCandidateForScreening> = resp
            .results
            .iter()
            .map(|item| SearchCandidateForScreening {
                title: item.title.clone(),
                domain: item.domain.clone(),
                snippet: item.snippet.clone(),
            })
            .collect();

        let Some(screening) = run_cancellable(
            &cancel,
            self.jev
                .screen_search_candidates(user_prompt, &query, &candidates, MAX_PICKED_SOURCES),
        )
        .await
        else {
            return Ok(None);
        };

        let mut selected_indices: Vec<usize> = Vec::new();
        for &idx in &screening.picked_indices {
            if idx < resp.results.len() && !selected_indices.contains(&idx) {
                selected_indices.push(idx);
                if selected_indices.len() >= MAX_PICKED_SOURCES {
                    break;
                }
            }
        }
        if selected_indices.is_empty() {
            selected_indices = (0..resp.results.len().min(2)).collect();
        }

        if is_cancelled(&cancel) {
            return Ok(None);
        }

        // 5. Parallel Isolated-Tab CDP Deep Read (top 2-3 selected URLs, 9s timeout per page)
        let deep_read_count = selected_indices
            .iter()
            .filter(|&&idx| !is_rich_api_snippet(&resp.results[idx]))
            .count();

        if deep_read_count > 0 {
            emit_status(
                &status_tx,
                format!("📖 正在无头打开精选的 {} 个网页精读…", deep_read_count),
                "headless-cdp",
            );
        }

        let fetch_futs = selected_indices
            .iter()
            .enumerate()
            .map(|(slot_idx, &item_idx)| {
                let item = &resp.results[item_idx];
                let url = item.url.clone();
                let skip_deep = is_rich_api_snippet(item);
                let cancel_ref = cancel.clone();
                let browser = Arc::clone(&self.browser);
                async move {
                    if skip_deep {
                        return (slot_idx, None);
                    }
                    let res = run_cancellable(
                        &cancel_ref,
                        tokio::time::timeout(DEEP_READ_TIMEOUT, browser.navigate_and_extract(&url)),
                    )
                    .await;
                    match res {
                        Some(Ok(Ok(digest))) if !digest.text_excerpt.trim().is_empty() => {
                            (slot_idx, Some(digest))
                        }
                        Some(Ok(Err(e))) => {
                            tracing::debug!(
                                url = %url,
                                error = %e,
                                "headless deep read failed; falling back to SERP snippet"
                            );
                            (slot_idx, None)
                        }
                        Some(Err(_)) => {
                            tracing::debug!(
                                url = %url,
                                "headless deep read timed out; falling back to SERP snippet"
                            );
                            (slot_idx, None)
                        }
                        _ => (slot_idx, None),
                    }
                }
            });

        let fetched_results: Vec<(usize, Option<PageDigest>)> = join_all(fetch_futs).await;
        if is_cancelled(&cancel) {
            return Ok(None);
        }

        let mut digests_by_slot: HashMap<usize, PageDigest> = HashMap::new();
        let mut page_slot_map: Vec<usize> = Vec::new();
        let mut page_inputs: Vec<PageForScreening> = Vec::new();

        for (slot_idx, maybe_digest) in fetched_results {
            if let Some(digest) = maybe_digest {
                let item = &resp.results[selected_indices[slot_idx]];
                let screen_title = if digest.title.trim().is_empty() {
                    item.title.clone()
                } else {
                    digest.title.clone()
                };
                let screen_url = if digest.url.trim().is_empty() {
                    item.url.clone()
                } else {
                    digest.url.clone()
                };
                page_slot_map.push(slot_idx);
                page_inputs.push(PageForScreening {
                    title: screen_title,
                    url: screen_url,
                    excerpt: truncate_chars(&normalize_whitespace(&digest.text_excerpt), 1200),
                });
                digests_by_slot.insert(slot_idx, digest);
            }
        }

        // 6. Fetched Page Content Admission Screen (drop login walls / CAPTCHA gates / error pages)
        let mut admitted_scores_by_slot: HashMap<usize, f64> = HashMap::new();
        if !page_inputs.is_empty() {
            let Some((admitted, page_screen_source)) = run_cancellable(
                &cancel,
                self.jev.screen_fetched_pages(user_prompt, &page_inputs),
            )
            .await
            else {
                return Ok(None);
            };
            let source_tag: DecisionSource = page_screen_source;
            tracing::debug!(
                source = source_tag.as_str(),
                admitted = admitted.len(),
                total = page_inputs.len(),
                "fetched page admission screening completed"
            );
            for (page_idx, score) in admitted {
                if !score.is_finite() || score < PAGE_ADMISSION_MIN_SCORE {
                    continue;
                }
                if let Some(&slot_idx) = page_slot_map.get(page_idx) {
                    admitted_scores_by_slot.insert(slot_idx, score.clamp(0.0, 1.0));
                }
            }
        }

        let mut sources: Vec<VerifiedWebSource> = Vec::new();
        for (slot_idx, &item_idx) in selected_indices.iter().enumerate() {
            let item = &resp.results[item_idx];
            let cand_relevance = screening
                .scores
                .get(item_idx)
                .copied()
                .filter(|s| s.is_finite())
                .unwrap_or_else(|| {
                    if screening.has_relevant.is_finite() && screening.has_relevant > 0.0 {
                        screening.has_relevant
                    } else {
                        0.55
                    }
                })
                .clamp(0.0, 1.0);

            if let (Some(digest), Some(&admitted_score)) = (
                digests_by_slot.get(&slot_idx),
                admitted_scores_by_slot.get(&slot_idx),
            ) {
                let excerpt = truncate_chars(
                    &normalize_whitespace(&digest.text_excerpt),
                    MAX_SOURCE_EXCERPT_CHARS,
                );
                if !excerpt.is_empty() {
                    let title = if digest.title.trim().is_empty() {
                        fallback_title(item)
                    } else {
                        normalize_whitespace(&digest.title)
                    };
                    let url = if digest.url.trim().is_empty() {
                        item.url.clone()
                    } else {
                        digest.url.clone()
                    };
                    sources.push(VerifiedWebSource {
                        title,
                        url,
                        domain: item.domain.clone(),
                        excerpt,
                        relevance: admitted_score,
                        deep_read: true,
                    });
                    continue;
                }
            }

            // Graceful fallback to SERP snippet when deep read was skipped, failed, or blocked as a wall.
            let snippet =
                truncate_chars(&normalize_whitespace(&item.snippet), MAX_SOURCE_EXCERPT_CHARS);
            if !snippet.is_empty() {
                sources.push(VerifiedWebSource {
                    title: fallback_title(item),
                    url: item.url.clone(),
                    domain: item.domain.clone(),
                    excerpt: snippet,
                    relevance: cand_relevance,
                    deep_read: false,
                });
            }
        }

        if sources.is_empty() {
            return Ok(None);
        }
        sources.truncate(MAX_PICKED_SOURCES);

        // 7. Format Grounded Context Pack
        let filter_source = screening.source.as_str().to_string();
        let (context_block, compact_summary) =
            format_grounded_context(&query, &resp.engine_used, &filter_source, &sources);

        Ok(Some(GroundedWebSearchResult {
            query,
            engine_used: resp.engine_used,
            filter_source,
            sources,
            context_block,
            compact_summary,
            total_ms: started.elapsed().as_millis() as u64,
        }))
    }

    /// Runs live grounded web search for a background research topic and synthesizes a concise
    /// brief using the active LLM (or returns an offline compact digest when no LLM is ready).
    pub async fn research_topic_brief(
        &self,
        system_prompt: &str,
        topic_query: &str,
        engine_hint: SearchEngine,
        cancel: Option<CancellationToken>,
    ) -> Result<Option<LlmCompletion>> {
        let Some(grounded) = self
            .search_and_ground(topic_query, engine_hint, None, cancel.clone())
            .await?
        else {
            return Ok(None);
        };

        if is_cancelled(&cancel) {
            return Ok(None);
        }

        let offline_fallback = || LlmCompletion {
            content: grounded.compact_summary.clone(),
            tokens_used: 0,
            provider_used: "headless-offline".to_string(),
            model_used: grounded.engine_used.clone(),
            first_token_ms: None,
            total_ms: grounded.total_ms,
        };

        if !self.llm.is_any_llm_ready() {
            return Ok(Some(offline_fallback()));
        }

        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: system_prompt.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!(
                    "{}\n\n请基于以上实时检索材料，围绕主题「{}」整理一份凝练、有独立视角的简报，并保留关键来源链接。",
                    grounded.context_block, topic_query
                ),
            },
        ];

        match run_cancellable(&cancel, self.llm.complete(&msgs, true)).await {
            None => Ok(None),
            Some(Ok(Some(mut comp))) => {
                comp.provider_used = format!("headless+{}", grounded.filter_source);
                Ok(Some(comp))
            }
            Some(Ok(None)) => Ok(Some(offline_fallback())),
            Some(Err(e)) => {
                tracing::warn!(
                    error = %e,
                    topic = %topic_query,
                    "LLM synthesis failed in research_topic_brief; falling back to headless compact summary"
                );
                Ok(Some(offline_fallback()))
            }
        }
    }

    async fn formulate_search_query(
        &self,
        user_prompt: &str,
        engine_hint: SearchEngine,
        cancel: &Option<CancellationToken>,
    ) -> (String, SearchEngine) {
        let fallback_query = extract_clean_search_query(user_prompt);
        if !self.llm.is_any_llm_ready() || is_cancelled(cancel) {
            return (fallback_query, engine_hint);
        }

        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: "Formulate a concise web search query for the user's request. \
                    Respond with STRICT JSON only (no markdown, no explanation): \
                    {\"query\":\"<concise search keywords>\",\"engine\":\"auto|academic|tech|wiki\"}. \
                    Keep Chinese for Chinese topics and English/bilingual terms for technical or academic topics. \
                    Use \"academic\" for papers/arXiv, \"tech\" for Hacker News/developer discussions, \
                    \"wiki\" for encyclopedic concepts/definitions, otherwise \"auto\"."
                    .to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: truncate_chars(user_prompt.trim(), 500),
            },
        ];

        let plan_res = run_cancellable(
            cancel,
            self.llm.complete_fast_json(&msgs, 96, QUERY_PLAN_TIMEOUT),
        )
        .await;

        let planned = plan_res
            .and_then(Result::ok)
            .flatten()
            .and_then(|comp| parse_query_plan_json(&comp.content, copy_engine(&engine_hint)));
        if let Some((planned_query, planned_engine)) = planned {
            return (planned_query, planned_engine);
        }

        (fallback_query, engine_hint)
    }

    async fn run_browser_search(
        &self,
        query: &str,
        engine: SearchEngine,
        cancel: &Option<CancellationToken>,
    ) -> BrowserSearchOutcome {
        let res = run_cancellable(
            cancel,
            tokio::time::timeout(
                SEARCH_TIMEOUT,
                self.browser.search_web(query, MAX_SERP_CANDIDATES, engine),
            ),
        )
        .await;

        match res {
            None => BrowserSearchOutcome::Cancelled,
            Some(Ok(Ok(resp))) if !resp.results.is_empty() => BrowserSearchOutcome::Found(resp),
            Some(Ok(Ok(_))) => BrowserSearchOutcome::Empty,
            Some(Ok(Err(e))) => {
                tracing::warn!(query = %query, error = %e, "headless browser search_web failed");
                BrowserSearchOutcome::Empty
            }
            Some(Err(_)) => {
                tracing::warn!(query = %query, "headless browser search_web timed out (18s)");
                BrowserSearchOutcome::Empty
            }
        }
    }
}

/// Strips Chinese and English conversational search prefixes, wake words, and stray punctuation,
/// returning a clean search query capped cleanly at `<= 90` characters.
pub fn extract_clean_search_query(prompt: &str) -> String {
    let original = normalize_whitespace(prompt);
    if original.is_empty() {
        return String::new();
    }

    const ZH_PREFIXES: &[&str] = &[
        "大肥鱼",
        "肥鱼",
        "鱼鱼",
        "能不能帮我",
        "可以帮我",
        "请帮我",
        "快帮我",
        "帮我再",
        "帮我",
        "帮忙",
        "请问",
        "麻烦你",
        "麻烦",
        "请你",
        "替我",
        "给我",
        "你好",
        "上网搜一下",
        "上网查一下",
        "联网搜一下",
        "联网查一下",
        "上网搜索",
        "上网查",
        "联网搜索",
        "联网查",
        "搜索一下",
        "查询一下",
        "搜一下",
        "查一下",
        "搜一搜",
        "查一查",
        "去搜一下",
        "去查一下",
        "搜下",
        "查下",
        "搜索",
        "查询",
        "找一下",
        "找一找",
        "了解一下",
        "看看",
    ];

    const EN_PREFIXES: &[&str] = &[
        "hey dafeiyu",
        "dafeiyu",
        "could you please",
        "can you please",
        "would you please",
        "could you",
        "can you",
        "would you",
        "please",
        "help me",
        "search the web for",
        "search online for",
        "web search for",
        "web search",
        "search for",
        "search about",
        "search",
        "look up",
        "lookup",
        "find out about",
        "find out",
        "check online for",
        "google",
        "bing",
    ];

    const ZH_SUFFIXES: &[&str] = &[
        "谢谢你",
        "谢谢",
        "感谢",
        "好不好",
        "可以吗",
        "好吗",
        "行吗",
        "上网查一下",
        "上网搜一下",
        "搜索一下",
        "查一下",
        "搜一下",
    ];

    const EN_SUFFIXES: &[&str] = &["thank you", "thanks", "please"];

    let mut cur = original.as_str();
    loop {
        let before_len = cur.len();
        cur = trim_leading_noise(cur);

        let mut stripped = false;
        for prefix in ZH_PREFIXES {
            if let Some(rest) = cur.strip_prefix(prefix) {
                cur = trim_leading_noise(rest);
                stripped = true;
                break;
            }
        }
        if !stripped {
            for prefix in EN_PREFIXES {
                if let Some(rest) = strip_ascii_prefix_ci(cur, prefix) {
                    cur = trim_leading_noise(rest);
                    break;
                }
            }
        }

        if cur.len() >= before_len {
            break;
        }
    }

    loop {
        let before_len = cur.len();
        cur = trim_trailing_noise(cur);

        let mut stripped = false;
        for suffix in ZH_SUFFIXES {
            if let Some(head) = cur.strip_suffix(suffix) {
                let candidate = trim_trailing_noise(head);
                if !candidate.is_empty() {
                    cur = candidate;
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            for suffix in EN_SUFFIXES {
                if let Some(head) = strip_ascii_suffix_ci(cur, suffix) {
                    let candidate = trim_trailing_noise(head);
                    if !candidate.is_empty() {
                        cur = candidate;
                        break;
                    }
                }
            }
        }

        if cur.len() >= before_len {
            break;
        }
    }

    let cleaned = cur.trim();
    let final_str = if cleaned.is_empty() {
        original.as_str()
    } else {
        cleaned
    };
    truncate_query_chars(final_str, MAX_QUERY_CHARS)
}

fn parse_query_plan_json(raw: &str, engine_hint: SearchEngine) -> Option<(String, SearchEngine)> {
    let json_slice = extract_json_object_slice(raw)?;
    let v: serde_json::Value = serde_json::from_str(json_slice).ok()?;

    let raw_query = v.get("query").and_then(|q| q.as_str())?;
    let clean_query = truncate_query_chars(&normalize_whitespace(raw_query), MAX_QUERY_CHARS);
    if clean_query.is_empty() {
        return None;
    }

    let chosen_engine = if matches!(engine_hint, SearchEngine::Auto) {
        match v
            .get("engine")
            .and_then(|e| e.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("academic" | "arxiv" | "paper" | "papers" | "scholar") => SearchEngine::Arxiv,
            Some("tech" | "hn" | "hackernews" | "hacker_news" | "hacker-news" | "dev") => {
                SearchEngine::HackerNews
            }
            Some("wiki" | "wikipedia" | "encyclopedia") => SearchEngine::Wikipedia,
            Some("baidu") => SearchEngine::Baidu,
            Some("bing") => SearchEngine::Bing,
            Some("duckduckgo" | "ddg") => SearchEngine::DuckDuckGo,
            _ => SearchEngine::Auto,
        }
    } else {
        engine_hint
    };

    Some((clean_query, chosen_engine))
}

fn format_grounded_context(
    query: &str,
    engine_used: &str,
    filter_source: &str,
    sources: &[VerifiedWebSource],
) -> (String, String) {
    let mut context = String::new();
    context.push_str(&format!(
        "[实时无头浏览器联网检索结果（检索词：「{}」 · 引擎：{} · 筛选：{}）]\n",
        query, engine_used, filter_source
    ));

    let mut summary_lines = Vec::with_capacity(sources.len());
    for (idx, src) in sources.iter().enumerate() {
        let num = idx + 1;
        let read_badge = if src.deep_read { "精读" } else { "摘要" };
        context.push_str(&format!(
            "[{}] {} ({}) [{}]\n{}\n\n",
            num, src.title, src.url, read_badge, src.excerpt
        ));

        let one_line_excerpt = truncate_chars(&normalize_whitespace(&src.excerpt), 140);
        let domain_label = if src.domain.trim().is_empty() {
            src.url.as_str()
        } else {
            src.domain.as_str()
        };
        summary_lines.push(format!(
            "- [{}] {} ({}) — {} {}",
            num, src.title, domain_label, one_line_excerpt, src.url
        ));
    }

    context.push_str(
        "（请基于以上刚刚实时检索到的网页内容，用大肥鱼自然可爱的口吻回答主人，并在合适位置简洁附上来源链接；不要编造未出现在检索结果中的事实。）",
    );

    (context, summary_lines.join("\n"))
}

fn emit_status(
    status_tx: &Option<UnboundedSender<(String, String)>>,
    label: impl Into<String>,
    provider: impl Into<String>,
) {
    if let Some(tx) = status_tx {
        let _ = tx.send((label.into(), provider.into()));
    }
}

fn is_cancelled(cancel: &Option<CancellationToken>) -> bool {
    cancel.as_ref().is_some_and(CancellationToken::is_cancelled)
}

async fn run_cancellable<F, T>(cancel: &Option<CancellationToken>, fut: F) -> Option<T>
where
    F: Future<Output = T>,
{
    match cancel {
        Some(token) => {
            if token.is_cancelled() {
                return None;
            }
            tokio::select! {
                biased;
                _ = token.cancelled() => None,
                res = fut => Some(res),
            }
        }
        None => Some(fut.await),
    }
}

fn copy_engine(engine: &SearchEngine) -> SearchEngine {
    match engine {
        SearchEngine::Auto => SearchEngine::Auto,
        SearchEngine::Bing => SearchEngine::Bing,
        SearchEngine::DuckDuckGo => SearchEngine::DuckDuckGo,
        SearchEngine::Baidu => SearchEngine::Baidu,
        SearchEngine::Wikipedia => SearchEngine::Wikipedia,
        SearchEngine::HackerNews => SearchEngine::HackerNews,
        SearchEngine::Arxiv => SearchEngine::Arxiv,
    }
}

fn is_rich_api_snippet(item: &SearchResultItem) -> bool {
    let src = item.source.to_ascii_lowercase();
    let domain = item.domain.to_ascii_lowercase();
    let is_api_source = src.contains("wikipedia")
        || src.contains("arxiv")
        || domain.ends_with("wikipedia.org")
        || domain.ends_with("arxiv.org");
    is_api_source && item.snippet.chars().count() >= RICH_API_SNIPPET_MIN_CHARS
}

fn fallback_title(item: &SearchResultItem) -> String {
    let cleaned = normalize_whitespace(&item.title);
    if !cleaned.is_empty() {
        cleaned
    } else if !item.domain.trim().is_empty() {
        item.domain.trim().to_string()
    } else {
        item.url.clone()
    }
}

fn extract_json_object_slice(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end < start {
        return None;
    }
    Some(&trimmed[start..=end])
}

fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trim_leading_noise(s: &str) -> &str {
    s.trim_start_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | '，'
                    | '.'
                    | '。'
                    | ':'
                    | '：'
                    | '、'
                    | ';'
                    | '；'
                    | '!'
                    | '！'
                    | '?'
                    | '？'
                    | '-'
                    | '—'
                    | '~'
                    | '～'
            )
    })
}

fn trim_trailing_noise(s: &str) -> &str {
    s.trim_end_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '?' | '？' | '!' | '！' | '。' | '.' | ',' | '，' | ';' | '；' | '~' | '～'
            )
    })
}

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = s.as_bytes();
    let pbytes = prefix.as_bytes();
    if bytes.len() < pbytes.len() || !bytes[..pbytes.len()].eq_ignore_ascii_case(pbytes) {
        return None;
    }
    let rest = &s[pbytes.len()..];
    if rest
        .chars()
        .next()
        .is_some_and(|next_ch| next_ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(rest)
}

fn strip_ascii_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let bytes = s.as_bytes();
    let sbytes = suffix.as_bytes();
    if bytes.len() < sbytes.len() {
        return None;
    }
    let start = bytes.len() - sbytes.len();
    if !bytes[start..].eq_ignore_ascii_case(sbytes) {
        return None;
    }
    let head = &s[..start];
    if head
        .chars()
        .next_back()
        .is_some_and(|prev_ch| prev_ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(head)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    text.chars().take(max_chars).collect()
}

fn truncate_query_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let cut: String = trimmed.chars().take(max_chars).collect();
    if let Some(last_space) = cut.rfind(' ').filter(|&pos| pos >= cut.len() / 2) {
        return cut[..last_space].trim().to_string();
    }
    cut.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_clean_search_query_strips_zh_en_prefixes_and_caps_length() {
        assert_eq!(
            extract_clean_search_query("大肥鱼，帮我上网查一下 Rust 1.85 有什么新特性？谢谢"),
            "Rust 1.85 有什么新特性"
        );
        assert_eq!(
            extract_clean_search_query("请问今天北京天气怎么样？"),
            "今天北京天气怎么样"
        );
        assert_eq!(
            extract_clean_search_query(
                "Please search for Cryo-ET subtomogram averaging papers 2025!"
            ),
            "Cryo-ET subtomogram averaging papers 2025"
        );
        // Word boundary guard: must not corrupt "searchable".
        assert_eq!(
            extract_clean_search_query("searchable encryption lattice schemes"),
            "searchable encryption lattice schemes"
        );
        // Very long CJK query is safely truncated to <= 90 chars.
        let long_prompt = format!("帮我搜一下 {}", "电镜断层扫描重构算法进展".repeat(15));
        let cleaned = extract_clean_search_query(&long_prompt);
        assert!(cleaned.chars().count() <= MAX_QUERY_CHARS);
        assert!(cleaned.starts_with("电镜断层扫描重构算法进展"));
    }

    #[test]
    fn parse_query_plan_json_respects_engine_hint_and_fences() {
        let fenced = "```json\n{\"query\": \"Cryo-ET deep learning denoising\", \"engine\": \"academic\"}\n```";
        let (q1, e1) = parse_query_plan_json(fenced, SearchEngine::Auto).expect("valid plan");
        assert_eq!(q1, "Cryo-ET deep learning denoising");
        assert!(matches!(e1, SearchEngine::Arxiv));

        // When engine_hint is explicit (non-Auto), LLM engine field must NOT override it.
        let (q2, e2) =
            parse_query_plan_json(fenced, SearchEngine::Wikipedia).expect("valid plan");
        assert_eq!(q2, "Cryo-ET deep learning denoising");
        assert!(matches!(e2, SearchEngine::Wikipedia));

        // Tech & wiki mappings work with Auto hint.
        let (_, e3) = parse_query_plan_json(
            "Result: {\"query\": \"SQLite WAL concurrency\", \"engine\": \"tech\"}",
            SearchEngine::Auto,
        )
        .unwrap();
        assert!(matches!(e3, SearchEngine::HackerNews));

        let (_, e4) = parse_query_plan_json(
            "{\"query\": \"Bowen differentiation\", \"engine\": \"wiki\"}",
            SearchEngine::Auto,
        )
        .unwrap();
        assert!(matches!(e4, SearchEngine::Wikipedia));

        // Empty query or malformed JSON falls back cleanly (None).
        assert!(parse_query_plan_json("{\"query\": \"   \", \"engine\": \"auto\"}", SearchEngine::Auto).is_none());
        assert!(parse_query_plan_json("not json at all", SearchEngine::Auto).is_none());
    }

    #[test]
    fn format_grounded_context_builds_structured_block_and_compact_summary() {
        let sources = vec![
            VerifiedWebSource {
                title: "Rust 2024 Edition Guide".to_string(),
                url: "https://doc.rust-lang.org/edition-guide/rust-2024/".to_string(),
                domain: "doc.rust-lang.org".to_string(),
                excerpt: "Rust 2024 stabilizes let chains, async closures, and gen reserved keyword."
                    .to_string(),
                relevance: 0.94,
                deep_read: true,
            },
            VerifiedWebSource {
                title: "arXiv: Cryo-ET Benchmark".to_string(),
                url: "https://arxiv.org/abs/2501.00001".to_string(),
                domain: "arxiv.org".to_string(),
                excerpt: "A benchmark suite for subtomogram classification in cellular cryo-ET."
                    .to_string(),
                relevance: 0.81,
                deep_read: false,
            },
        ];

        let (block, summary) =
            format_grounded_context("Rust 2024", "bing", "remote_jev", &sources);

        assert!(block.contains(
            "[实时无头浏览器联网检索结果（检索词：「Rust 2024」 · 引擎：bing · 筛选：remote_jev）]"
        ));
        assert!(block.contains("[1] Rust 2024 Edition Guide (https://doc.rust-lang.org/edition-guide/rust-2024/) [精读]"));
        assert!(block.contains("[2] arXiv: Cryo-ET Benchmark (https://arxiv.org/abs/2501.00001) [摘要]"));
        assert!(block.contains("大肥鱼"));

        let summary_lines: Vec<&str> = summary.lines().collect();
        assert_eq!(summary_lines.len(), 2);
        assert!(summary_lines[0].contains("[1] Rust 2024 Edition Guide (doc.rust-lang.org)"));
        assert!(summary_lines[1].contains("[2] arXiv: Cryo-ET Benchmark (arxiv.org)"));
    }
}
