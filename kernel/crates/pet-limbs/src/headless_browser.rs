use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use pet_spine::{
    HeadlessBrowserConfig, LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel, PetPaths,
};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT_LANGUAGE};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;

const CHROME_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const DEFAULT_ACCEPT_LANGUAGE: &str = "zh-CN,zh;q=0.9,en;q=0.8";
const MAX_EXCERPT_CHARS: usize = 12000;
const MAX_PAGE_LINKS: usize = 25;

const EXTRACT_PAGE_JS: &str = r#"(function() {
  const title = document.title || '';
  const url = window.location.href || '';
  function cleanNodeText(el) {
    if (!el) return '';
    const live = (el.innerText || '').replace(/\s+/g, ' ').trim();
    if (live.length > 0) return live;
    const clone = el.cloneNode(true);
    clone.querySelectorAll('script, style, noscript').forEach(n => n.remove());
    const parts = [];
    const walker = document.createTreeWalker(clone, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      const t = (node.nodeValue || '').trim();
      if (t) parts.push(t);
    }
    return parts.join(' ').replace(/\s+/g, ' ').trim();
  }
  let chosen = null;
  let chosenText = '';
  const firstMain = document.querySelector('article, main, [role="main"]');
  if (firstMain) {
    const t = cleanNodeText(firstMain);
    if (t.length >= 220) {
      chosen = firstMain;
      chosenText = t;
    }
  }
  if (!chosen) {
    for (const cand of document.querySelectorAll('article, main, [role="main"]')) {
      if (cand === firstMain) continue;
      const t = cleanNodeText(cand);
      if (t.length >= 220) {
        chosen = cand;
        chosenText = t;
        break;
      }
    }
  }
  const cleanText = (chosen ? chosenText : cleanNodeText(document.body)).slice(0, 12000);
  const links = [];
  const seen = new Set();
  const scopes = chosen ? [chosen, document] : [document];
  for (const scope of scopes) {
    for (const a of scope.querySelectorAll('a[href]')) {
      const href = a.href;
      const text = (a.innerText || a.textContent || '').replace(/\s+/g, ' ').trim();
      if (!href || !href.startsWith('http') || text.length < 4 || seen.has(href)) continue;
      seen.add(href);
      links.push({ text: text.slice(0, 120), href });
      if (links.length >= 25) break;
    }
    if (links.length >= 25) break;
  }
  return JSON.stringify({ title, url, text_excerpt: cleanText, links });
})()"#;

const EXTRACT_BING_SERP_JS: &str = r#"(function() {
  const items = [];
  const seen = new Set();
  for (const li of document.querySelectorAll('li.b_algo')) {
    const a = li.querySelector('h2 a[href], .b_tpcn a[href], a[href]');
    if (!a) continue;
    const title = (a.innerText || a.textContent || '').replace(/\s+/g, ' ').trim();
    const rawHref = a.href || a.getAttribute('href') || '';
    if (!title || !rawHref || seen.has(rawHref)) continue;
    const snipEl = li.querySelector('.b_caption p, .b_algoSlug, p.b_lineclamp2, p.b_lineclamp3, p.b_lineclamp4, .b_paractl, p');
    const snippet = snipEl ? (snipEl.innerText || snipEl.textContent || '').replace(/\s+/g, ' ').trim() : '';
    seen.add(rawHref);
    items.push({ title: title.slice(0, 200), url: rawHref, snippet: snippet.slice(0, 400) });
    if (items.length >= 15) break;
  }
  return JSON.stringify(items);
})()"#;

const EXTRACT_BAIDU_SERP_JS: &str = r#"(function() {
  const items = [];
  const seen = new Set();
  const containers = document.querySelectorAll('#content_left .c-container, .result.c-container, .c-container');
  for (const el of containers) {
    if (el.querySelector('[data-tuiguang]') || el.classList.contains('EC_ppim_new_gap_bottom')) continue;
    const a = el.querySelector('h3 a[href], h3.t a[href]');
    if (!a) continue;
    const title = (a.innerText || a.textContent || '').replace(/\s+/g, ' ').trim();
    const mu = (el.getAttribute('mu') || '').trim();
    const href = (mu && (mu.startsWith('http://') || mu.startsWith('https://'))) ? mu : (a.href || '');
    if (!title || !href || seen.has(href)) continue;
    const snipEl = el.querySelector('.content-right_8Zs40, .c-abstract, .c-span-last, [class*="content-right"], [class*="summary"], .c-font-normal');
    let snippet = snipEl ? (snipEl.innerText || snipEl.textContent || '') : (el.innerText || '');
    snippet = snippet.replace(/\s+/g, ' ').trim();
    if (snippet.startsWith(title)) snippet = snippet.slice(title.length).trim();
    seen.add(href);
    items.push({ title: title.slice(0, 200), url: href, snippet: snippet.slice(0, 400) });
    if (items.length >= 15) break;
  }
  return JSON.stringify(items);
})()"#;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchEngine {
    #[default]
    Auto,
    Bing,
    #[serde(rename = "duckduckgo", alias = "duck_duck_go", alias = "ddg")]
    DuckDuckGo,
    Baidu,
    #[serde(alias = "wiki")]
    Wikipedia,
    #[serde(alias = "hackernews", alias = "hn")]
    HackerNews,
    Arxiv,
}

impl SearchEngine {
    fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bing" => Self::Bing,
            "duckduckgo" | "duck_duck_go" | "ddg" => Self::DuckDuckGo,
            "baidu" => Self::Baidu,
            "wikipedia" | "wiki" => Self::Wikipedia,
            "hacker_news" | "hackernews" | "hn" => Self::HackerNews,
            "arxiv" => Self::Arxiv,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub domain: String,
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WebSearchResponse {
    pub query: String,
    pub engine_used: String,
    pub results: Vec<SearchResultItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageLink {
    pub text: String,
    pub href: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageDigest {
    pub url: String,
    pub title: String,
    pub text_excerpt: String,
    pub links: Vec<PageLink>,
    pub backend: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurfingDiscovery {
    pub seed_url: String,
    pub visited_pages: Vec<PageDigest>,
    pub highlight_summary: String,
}

#[derive(Deserialize)]
struct RawExtract {
    title: String,
    url: String,
    text_excerpt: String,
    links: Vec<PageLink>,
}

#[derive(Deserialize)]
struct RawSerpItem {
    title: String,
    url: String,
    #[serde(default)]
    snippet: String,
}

struct ManagedChrome {
    child: Child,
    port: u16,
    browser_ws_url: String,
}

impl Drop for ManagedChrome {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Built-in Silent Headless Browser driven via Chrome DevTools Protocol (CDP).
/// Operates inside an isolated profile (`~/.pet/workbench/browser-profile`) and invisible
/// headless viewport — NEVER touches the user's visible browser or physical mouse.
pub struct SilentHeadlessBrowser {
    paths: PetPaths,
    config: HeadlessBrowserConfig,
    allow_loopback: bool,
    chrome: Arc<Mutex<Option<ManagedChrome>>>,
    http: reqwest::Client,
}

impl SilentHeadlessBrowser {
    pub fn new(paths: PetPaths, config: HeadlessBrowserConfig) -> Self {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            ACCEPT_LANGUAGE,
            HeaderValue::from_static(DEFAULT_ACCEPT_LANGUAGE),
        );
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .user_agent(CHROME_USER_AGENT)
            .default_headers(default_headers)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            paths,
            config,
            allow_loopback: false,
            chrome: Arc::new(Mutex::new(None)),
            http,
        }
    }

    pub fn with_allow_loopback(mut self, allow: bool) -> Self {
        self.allow_loopback = allow;
        self
    }

    pub fn discover_chromium_binary(&self) -> Option<PathBuf> {
        if !self.config.chrome_path.trim().is_empty() {
            let p = PathBuf::from(self.config.chrome_path.trim());
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(env_path) = std::env::var("PET_CHROME_PATH") {
            let p = PathBuf::from(env_path);
            if p.is_file() {
                return Some(p);
            }
        }
        let candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ];
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    /// Validates URL scheme & privacy domain blocklist before navigating.
    pub fn validate_url(&self, raw_url: &str) -> Result<String> {
        let trimmed = raw_url.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            bail!("Blocked unsupported URL scheme (only http/https allowed): {trimmed}");
        }
        let host = extract_raw_host(&lower);
        if host.is_empty() {
            bail!("Blocked malformed URL with empty host: {trimmed}");
        }

        if host == "169.254.169.254" || host == "metadata.google.internal" {
            bail!("Blocked cloud metadata endpoint: {host}");
        }
        if !self.allow_loopback && (host == "localhost" || host == "127.0.0.1" || host == "::1") {
            bail!("Blocked loopback address during autonomous surfing: {host}");
        }
        for blocked in &self.config.blocked_domains {
            let b = blocked.trim().to_ascii_lowercase();
            if !b.is_empty() && (host == b || host.ends_with(&format!(".{b}"))) {
                bail!("Blocked sensitive domain by privacy guard: {host}");
            }
        }
        Ok(trimmed.to_string())
    }

    async fn ensure_chrome_running(&self) -> Result<(u16, String)> {
        let mut guard = self.chrome.lock().await;
        if let Some(ref mut mc) = *guard {
            if mc.child.try_wait().ok().flatten().is_none() {
                return Ok((mc.port, mc.browser_ws_url.clone()));
            }
            *guard = None;
        }

        let chrome_bin = self
            .discover_chromium_binary()
            .context("No Chrome/Chromium binary found on host")?;

        let profile_dir = self.paths.workbench_browser_profile_dir();
        std::fs::create_dir_all(&profile_dir)?;

        let mut cmd = Command::new(&chrome_bin);
        cmd.args([
            "--headless=new",
            "--disable-gpu",
            "--disable-extensions",
            "--mute-audio",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-sync",
            "--disable-background-networking",
            "--remote-debugging-port=0",
            "--window-size=1280,800",
            "--lang=zh-CN",
        ])
        .arg(format!("--user-agent={CHROME_USER_AGENT}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("about:blank")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());

        let mut child = cmd
            .spawn()
            .with_context(|| format!("launch headless Chrome at {}", chrome_bin.display()))?;

        let stderr = child
            .stderr
            .take()
            .context("capture headless Chrome stderr")?;
        let mut lines = BufReader::new(stderr).lines();

        let ws_url = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(idx) = line.find("ws://127.0.0.1:") {
                    return Ok::<String, anyhow::Error>(line[idx..].trim().to_string());
                }
            }
            bail!("headless Chrome exited before reporting DevTools WebSocket URL")
        })
        .await
        .context("timed out waiting for headless Chrome DevTools endpoint")??;

        let port = ws_url
            .strip_prefix("ws://127.0.0.1:")
            .and_then(|rest| rest.split('/').next())
            .and_then(|p| p.parse::<u16>().ok())
            .context("parse DevTools port from WebSocket URL")?;

        tracing::info!(port, "Built-in Silent Headless Browser (CDP) online");
        *guard = Some(ManagedChrome {
            child,
            port,
            browser_ws_url: ws_url.clone(),
        });
        Ok((port, ws_url))
    }

    async fn resolve_page_ws_url(&self, port: u16, browser_ws_url: &str) -> Result<String> {
        let list_url = format!("http://127.0.0.1:{port}/json/list");
        let resp = self.http.get(&list_url).send().await?;
        let targets: Vec<serde_json::Value> = resp.json().await?;
        for t in &targets {
            if t.get("type").and_then(|v| v.as_str()) == Some("page")
                && let Some(ws) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str())
            {
                return Ok(ws.to_string());
            }
        }
        // Create a fresh page target via browser-level CDP if none exist
        let (mut ws, _) = tokio_tungstenite::connect_async(browser_ws_url).await?;
        let req = serde_json::json!({
            "id": 1,
            "method": "Target.createTarget",
            "params": { "url": "about:blank" }
        });
        ws.send(Message::Text(req.to_string().into())).await?;
        let _ = ws.next().await;

        let targets: Vec<serde_json::Value> = self.http.get(&list_url).send().await?.json().await?;
        for t in &targets {
            if t.get("type").and_then(|v| v.as_str()) == Some("page")
                && let Some(ws) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str())
            {
                return Ok(ws.to_string());
            }
        }
        bail!("unable to obtain CDP page WebSocket target")
    }

    async fn resolve_target_ws_url(&self, port: u16, target_id: &str) -> String {
        let list_url = format!("http://127.0.0.1:{port}/json/list");
        if let Ok(resp) = self
            .http
            .get(&list_url)
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await
            && let Ok(targets) = resp.json::<Vec<serde_json::Value>>().await
        {
            for t in &targets {
                if t.get("id").and_then(|v| v.as_str()) == Some(target_id)
                    && let Some(ws) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str())
                {
                    return ws.to_string();
                }
            }
        }
        format!("ws://127.0.0.1:{port}/devtools/page/{target_id}")
    }

    async fn run_js_on_target(
        &self,
        port: u16,
        target_id: &str,
        url: &str,
        js: &str,
        settle_ms: u64,
    ) -> Result<String> {
        let page_ws_url = self.resolve_target_ws_url(port, target_id).await;
        let (mut ws, _) = tokio_tungstenite::connect_async(&page_ws_url)
            .await
            .context("connect to isolated CDP page websocket")?;

        let _ = cdp_call(&mut ws, 1, "Page.enable", serde_json::json!({})).await?;
        let _ = cdp_call(&mut ws, 2, "Runtime.enable", serde_json::json!({})).await?;
        let nav = cdp_call(
            &mut ws,
            3,
            "Page.navigate",
            serde_json::json!({ "url": url }),
        )
        .await?;

        if let Some(err_text) = nav.pointer("/result/errorText").and_then(|v| v.as_str())
            && !err_text.is_empty()
            && !err_text.contains("ERR_ABORTED")
        {
            let _ = ws.close(None).await;
            bail!("CDP Page.navigate failed for {url}: {err_text}");
        }

        // Poll document.readyState up to ~7s, verifying navigation left about:blank
        let expect_non_blank = url != "about:blank";
        let poll_start = tokio::time::Instant::now();
        let max_wait = std::time::Duration::from_secs(7);
        let mut reached_complete = false;

        for step in 0..20u64 {
            tokio::time::sleep(std::time::Duration::from_millis(350)).await;
            let ready = cdp_call(
                &mut ws,
                10 + step,
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "JSON.stringify({state:document.readyState,href:window.location.href})",
                    "returnByValue": true
                }),
            )
            .await?;

            if let Some(raw_state) = ready.pointer("/result/result/value").and_then(|v| v.as_str())
                && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw_state)
            {
                let state = parsed.get("state").and_then(|v| v.as_str()).unwrap_or("");
                let href = parsed.get("href").and_then(|v| v.as_str()).unwrap_or("");
                let committed = !expect_non_blank || (href != "about:blank" && !href.is_empty());
                if committed && state == "complete" {
                    reached_complete = true;
                    break;
                }
                if committed
                    && state == "interactive"
                    && poll_start.elapsed() >= std::time::Duration::from_millis(5500)
                {
                    break;
                }
            }

            if poll_start.elapsed() >= max_wait {
                break;
            }
        }

        if reached_complete && settle_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(settle_ms)).await;
        }

        let eval = cdp_call(
            &mut ws,
            100,
            "Runtime.evaluate",
            serde_json::json!({
                "expression": js,
                "returnByValue": true,
                "awaitPromise": true
            }),
        )
        .await?;

        let _ = ws.close(None).await;

        if let Some(exc) = eval.pointer("/result/exceptionDetails") {
            bail!("CDP Runtime.evaluate threw exception: {exc}");
        }

        let raw_val = eval
            .pointer("/result/result/value")
            .and_then(|v| v.as_str())
            .context("CDP Runtime.evaluate returned no string value")?;

        Ok(raw_val.to_string())
    }

    /// Opens an isolated CDP tab, navigates to `url`, waits for readiness + `settle_ms`,
    /// evaluates `js`, and ALWAYS closes the tab before returning (even on error).
    async fn eval_in_isolated_tab(&self, url: &str, js: &str, settle_ms: u64) -> Result<String> {
        let (port, browser_ws_url) = self.ensure_chrome_running().await?;
        let (mut browser_ws, _) = tokio_tungstenite::connect_async(&browser_ws_url)
            .await
            .context("connect to CDP browser websocket")?;

        let created = cdp_call(
            &mut browser_ws,
            1,
            "Target.createTarget",
            serde_json::json!({ "url": "about:blank" }),
        )
        .await
        .context("CDP Target.createTarget failed")?;

        let target_id = created
            .pointer("/result/targetId")
            .and_then(|v| v.as_str())
            .context("CDP Target.createTarget returned no targetId")?
            .to_string();

        let eval_result = self
            .run_js_on_target(port, &target_id, url, js, settle_ms)
            .await;

        // Always close the isolated target to prevent tab leaks
        let close_res = cdp_call(
            &mut browser_ws,
            2,
            "Target.closeTarget",
            serde_json::json!({ "targetId": target_id }),
        )
        .await;
        if let Err(e) = close_res {
            tracing::debug!(
                target_id = %target_id,
                error = %e,
                "Retrying CDP Target.closeTarget on fresh browser websocket"
            );
            if let Ok((mut retry_ws, _)) = tokio_tungstenite::connect_async(&browser_ws_url).await
            {
                let _ = cdp_call(
                    &mut retry_ws,
                    1,
                    "Target.closeTarget",
                    serde_json::json!({ "targetId": target_id }),
                )
                .await;
                let _ = retry_ws.close(None).await;
            }
        }
        let _ = browser_ws.close(None).await;

        eval_result
    }

    /// Silently navigates to `url` inside the hidden CDP headless browser, waits for JS hydration,
    /// and extracts readable title, text excerpt, and clickable links.
    pub async fn navigate_and_extract(&self, url: &str) -> Result<PageDigest> {
        let safe_url = self.validate_url(url)?;

        if self.config.enabled {
            match self.navigate_via_cdp(&safe_url).await {
                Ok(digest) => return Ok(digest),
                Err(e) => {
                    tracing::warn!(
                        url = %safe_url,
                        error = %e,
                        "CDP headless navigation fallback to lightweight HTTP reader"
                    );
                }
            }
        }

        self.navigate_via_http_fallback(&safe_url).await
    }

    async fn navigate_via_cdp(&self, url: &str) -> Result<PageDigest> {
        let raw_json = match self.eval_in_isolated_tab(url, EXTRACT_PAGE_JS, 450).await {
            Ok(raw) => raw,
            Err(isolated_err) => {
                let err_chain = format!("{isolated_err:#}");
                let is_target_creation_err = err_chain.contains("Target.createTarget")
                    || err_chain.contains("CDP browser websocket")
                    || err_chain.contains("isolated CDP page websocket");
                if !is_target_creation_err {
                    return Err(isolated_err);
                }
                tracing::debug!(
                    url = %url,
                    error = %isolated_err,
                    "Isolated CDP tab creation failed; falling back to shared CDP page target"
                );
                self.navigate_via_shared_cdp_tab(url).await?
            }
        };

        let parsed: RawExtract = serde_json::from_str(&raw_json)?;
        Ok(PageDigest {
            url: parsed.url,
            title: parsed.title,
            text_excerpt: parsed.text_excerpt,
            links: parsed.links,
            backend: "cdp_headless_chrome".to_string(),
        })
    }

    async fn navigate_via_shared_cdp_tab(&self, url: &str) -> Result<String> {
        let (port, browser_ws) = self.ensure_chrome_running().await?;
        let page_ws_url = self.resolve_page_ws_url(port, &browser_ws).await?;
        let (mut ws, _) = tokio_tungstenite::connect_async(&page_ws_url)
            .await
            .context("connect to CDP page websocket")?;

        let _ = cdp_call(&mut ws, 1, "Page.enable", serde_json::json!({})).await?;
        let _ = cdp_call(&mut ws, 2, "Runtime.enable", serde_json::json!({})).await?;
        let _ = cdp_call(
            &mut ws,
            3,
            "Page.navigate",
            serde_json::json!({ "url": url }),
        )
        .await?;

        // Poll document.readyState up to ~5.6s so client-side JS frameworks finish hydrating
        for step in 0..16 {
            tokio::time::sleep(std::time::Duration::from_millis(350)).await;
            let ready = cdp_call(
                &mut ws,
                10 + step,
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "document.readyState",
                    "returnByValue": true
                }),
            )
            .await?;
            let state = ready
                .pointer("/result/result/value")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if state == "complete" && step >= 1 {
                break;
            }
        }

        let eval = cdp_call(
            &mut ws,
            50,
            "Runtime.evaluate",
            serde_json::json!({
                "expression": EXTRACT_PAGE_JS,
                "returnByValue": true
            }),
        )
        .await?;

        let raw_json = eval
            .pointer("/result/result/value")
            .and_then(|v| v.as_str())
            .context("CDP Runtime.evaluate returned no string value")?
            .to_string();
        let _ = ws.close(None).await;

        Ok(raw_json)
    }

    /// Clicks an element by CSS selector inside the headless browser and returns updated page digest.
    pub async fn click_selector(&self, url: &str, selector: &str) -> Result<PageDigest> {
        let safe_url = self.validate_url(url)?;
        let (port, browser_ws) = self.ensure_chrome_running().await?;
        let page_ws_url = self.resolve_page_ws_url(port, &browser_ws).await?;
        let (mut ws, _) = tokio_tungstenite::connect_async(&page_ws_url).await?;

        let _ = cdp_call(&mut ws, 1, "Page.enable", serde_json::json!({})).await?;
        let _ = cdp_call(&mut ws, 2, "Runtime.enable", serde_json::json!({})).await?;
        let _ = cdp_call(
            &mut ws,
            3,
            "Page.navigate",
            serde_json::json!({ "url": safe_url }),
        )
        .await?;
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;

        let click_js = format!(
            r#"(function() {{ const el = document.querySelector({}); if (el) {{ el.click(); return 'clicked'; }} return 'not_found'; }})()"#,
            serde_json::to_string(selector)?
        );
        let _ = cdp_call(
            &mut ws,
            4,
            "Runtime.evaluate",
            serde_json::json!({ "expression": click_js, "returnByValue": true }),
        )
        .await?;
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;

        let eval = cdp_call(
            &mut ws,
            5,
            "Runtime.evaluate",
            serde_json::json!({ "expression": EXTRACT_PAGE_JS, "returnByValue": true }),
        )
        .await?;
        let raw_json = eval
            .pointer("/result/result/value")
            .and_then(|v| v.as_str())
            .context("missing post-click page digest")?;
        let parsed: RawExtract = serde_json::from_str(raw_json)?;
        let _ = ws.close(None).await;

        Ok(PageDigest {
            url: parsed.url,
            title: parsed.title,
            text_excerpt: parsed.text_excerpt,
            links: parsed.links,
            backend: "cdp_headless_chrome".to_string(),
        })
    }

    /// Captures a headless PNG screenshot (base64) of `url` without opening any visible window.
    pub async fn capture_screenshot_base64(&self, url: &str) -> Result<String> {
        let safe_url = self.validate_url(url)?;
        let (port, browser_ws) = self.ensure_chrome_running().await?;
        let page_ws_url = self.resolve_page_ws_url(port, &browser_ws).await?;
        let (mut ws, _) = tokio_tungstenite::connect_async(&page_ws_url).await?;

        let _ = cdp_call(&mut ws, 1, "Page.enable", serde_json::json!({})).await?;
        let _ = cdp_call(
            &mut ws,
            2,
            "Page.navigate",
            serde_json::json!({ "url": safe_url }),
        )
        .await?;
        tokio::time::sleep(std::time::Duration::from_millis(1000)).await;

        let shot = cdp_call(
            &mut ws,
            3,
            "Page.captureScreenshot",
            serde_json::json!({ "format": "png" }),
        )
        .await?;
        let data = shot
            .pointer("/result/data")
            .and_then(|v| v.as_str())
            .context("missing screenshot base64 data")?
            .to_string();
        let _ = ws.close(None).await;
        Ok(data)
    }

    /// Multi-engine web search with automatic fallback across open engines and privacy/ad hygiene.
    pub async fn search_web(
        &self,
        query: &str,
        max_results: usize,
        engine: SearchEngine,
    ) -> Result<WebSearchResponse> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            bail!("Search query must not be empty");
        }
        let limit = max_results.clamp(1, 15);

        match engine {
            SearchEngine::Bing => {
                let raw = self.search_bing(trimmed).await?;
                let results = self.sanitize_search_results(raw, limit);
                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used: "bing".to_string(),
                    results,
                })
            }
            SearchEngine::DuckDuckGo => {
                let raw = self.search_duckduckgo_html(trimmed).await?;
                let results = self.sanitize_search_results(raw, limit);
                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used: "duckduckgo".to_string(),
                    results,
                })
            }
            SearchEngine::Baidu => {
                let raw = self.search_baidu_cdp(trimmed).await?;
                let results = self.sanitize_search_results(raw, limit);
                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used: "baidu".to_string(),
                    results,
                })
            }
            SearchEngine::Wikipedia => {
                let raw = self.search_wikipedia_api(trimmed, limit).await?;
                let results = self.sanitize_search_results(raw, limit);
                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used: "wikipedia".to_string(),
                    results,
                })
            }
            SearchEngine::HackerNews => {
                let raw = self.search_hn_algolia(trimmed, limit).await?;
                let results = self.sanitize_search_results(raw, limit);
                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used: "hacker_news".to_string(),
                    results,
                })
            }
            SearchEngine::Arxiv => {
                let raw = self.search_arxiv_atom(trimmed, limit).await?;
                let results = self.sanitize_search_results(raw, limit);
                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used: "arxiv".to_string(),
                    results,
                })
            }
            SearchEngine::Auto => {
                let is_cjk = contains_cjk(trimmed);
                let target_min = limit.min(3);
                let mut current: Vec<SearchResultItem> = Vec::new();
                let mut used_engines: Vec<&'static str> = Vec::new();

                if is_cjk {
                    // CJK cascade: Bing (CDP -> HTTP) -> if <3 supplement with DDG HTML
                    // -> if still empty Baidu CDP -> if still empty Wikipedia API
                    match self.search_bing(trimmed).await {
                        Ok(items) => {
                            let before = current.len();
                            current.extend(items);
                            current = self.sanitize_search_results(current, limit);
                            if current.len() > before {
                                used_engines.push("bing");
                            }
                        }
                        Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto CJK Bing search failed"),
                    }

                    if current.len() < target_min {
                        match self.search_duckduckgo_html(trimmed).await {
                            Ok(items) => {
                                let before = current.len();
                                current.extend(items);
                                current = self.sanitize_search_results(current, limit);
                                if current.len() > before {
                                    used_engines.push("duckduckgo");
                                }
                            }
                            Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto CJK DuckDuckGo fallback failed"),
                        }
                    }

                    if current.is_empty() {
                        match self.search_baidu_cdp(trimmed).await {
                            Ok(items) => {
                                current = self.sanitize_search_results(items, limit);
                                if !current.is_empty() {
                                    used_engines.push("baidu");
                                }
                            }
                            Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto CJK Baidu fallback failed"),
                        }
                    }

                    if current.is_empty() {
                        match self.search_wikipedia_api(trimmed, limit).await {
                            Ok(items) => {
                                current = self.sanitize_search_results(items, limit);
                                if !current.is_empty() {
                                    used_engines.push("wikipedia");
                                }
                            }
                            Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto CJK Wikipedia fallback failed"),
                        }
                    }
                } else {
                    // Non-CJK cascade: DDG HTML -> if <3 supplement with Bing (CDP -> HTTP)
                    // -> if still empty Wikipedia / HN API
                    match self.search_duckduckgo_html(trimmed).await {
                        Ok(items) => {
                            let before = current.len();
                            current.extend(items);
                            current = self.sanitize_search_results(current, limit);
                            if current.len() > before {
                                used_engines.push("duckduckgo");
                            }
                        }
                        Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto DuckDuckGo search failed"),
                    }

                    if current.len() < target_min {
                        match self.search_bing(trimmed).await {
                            Ok(items) => {
                                let before = current.len();
                                current.extend(items);
                                current = self.sanitize_search_results(current, limit);
                                if current.len() > before {
                                    used_engines.push("bing");
                                }
                            }
                            Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto Bing fallback failed"),
                        }
                    }

                    if current.is_empty() {
                        match self.search_wikipedia_api(trimmed, limit).await {
                            Ok(items) => {
                                current = self.sanitize_search_results(items, limit);
                                if !current.is_empty() {
                                    used_engines.push("wikipedia");
                                }
                            }
                            Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto Wikipedia fallback failed"),
                        }

                        if current.len() < target_min {
                            match self.search_hn_algolia(trimmed, limit).await {
                                Ok(items) => {
                                    let before = current.len();
                                    current.extend(items);
                                    current = self.sanitize_search_results(current, limit);
                                    if current.len() > before {
                                        used_engines.push("hacker_news");
                                    }
                                }
                                Err(e) => tracing::debug!(query = %trimmed, error = %e, "Auto HN Algolia fallback failed"),
                            }
                        }
                    }
                }

                let engine_used = if used_engines.is_empty() {
                    "none".to_string()
                } else {
                    used_engines.join("+")
                };

                Ok(WebSearchResponse {
                    query: trimmed.to_string(),
                    engine_used,
                    results: current,
                })
            }
        }
    }

    async fn search_duckduckgo_html(&self, query: &str) -> Result<Vec<SearchResultItem>> {
        let url = format!(
            "https://html.duckduckgo.com/html/?q={}",
            percent_encode(query)
        );
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .context("DuckDuckGo HTML GET")?;
        if !resp.status().is_success() {
            bail!("DuckDuckGo HTML returned HTTP {}", resp.status());
        }
        let html = resp.text().await.context("read DuckDuckGo HTML body")?;
        Ok(parse_duckduckgo_html(&html))
    }

    async fn search_bing(&self, query: &str) -> Result<Vec<SearchResultItem>> {
        let url = format!(
            "https://www.bing.com/search?q={}&count=10",
            percent_encode(query)
        );
        if self.config.enabled {
            match self
                .eval_in_isolated_tab(&url, EXTRACT_BING_SERP_JS, 500)
                .await
            {
                Ok(raw_json) => {
                    if let Ok(raw_items) = serde_json::from_str::<Vec<RawSerpItem>>(&raw_json) {
                        let mapped: Vec<SearchResultItem> = raw_items
                            .into_iter()
                            .map(|item| {
                                let resolved = decode_bing_redirect_url(&item.url);
                                let domain = extract_domain(&resolved);
                                SearchResultItem {
                                    title: collapse_whitespace(&item.title),
                                    url: resolved,
                                    snippet: collapse_whitespace(&item.snippet),
                                    domain,
                                    source: "bing".to_string(),
                                }
                            })
                            .collect();
                        if !self.sanitize_search_results(mapped.clone(), 15).is_empty() {
                            return Ok(mapped);
                        }
                    }
                }
                Err(e) => {
                    tracing::debug!(
                        query = %query,
                        error = %e,
                        "Bing CDP search failed; falling back to Bing HTTP HTML parser"
                    );
                }
            }
        }

        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .context("Bing HTTP GET")?;
        if !resp.status().is_success() {
            bail!("Bing HTTP returned status {}", resp.status());
        }
        let html = resp.text().await.context("read Bing HTML body")?;
        Ok(parse_bing_html(&html))
    }

    async fn search_baidu_cdp(&self, query: &str) -> Result<Vec<SearchResultItem>> {
        if !self.config.enabled {
            bail!("Headless browser is disabled; Baidu CDP search unavailable");
        }
        let url = format!("https://www.baidu.com/s?wd={}", percent_encode(query));
        let raw_json = self
            .eval_in_isolated_tab(&url, EXTRACT_BAIDU_SERP_JS, 600)
            .await
            .context("Baidu CDP search")?;
        let raw_items: Vec<RawSerpItem> =
            serde_json::from_str(&raw_json).context("parse Baidu CDP SERP JSON")?;
        Ok(raw_items
            .into_iter()
            .map(|item| {
                let domain = extract_domain(&item.url);
                SearchResultItem {
                    title: collapse_whitespace(&item.title),
                    url: item.url.trim().to_string(),
                    snippet: collapse_whitespace(&item.snippet),
                    domain,
                    source: "baidu".to_string(),
                }
            })
            .collect())
    }

    async fn search_wikipedia_api(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<Vec<SearchResultItem>> {
        let host = if contains_cjk(query) {
            "zh.wikipedia.org"
        } else {
            "en.wikipedia.org"
        };
        let srlimit = max_results.clamp(6, 15);
        let url = format!(
            "https://{host}/w/api.php?action=query&list=search&srsearch={}&format=json&srlimit={srlimit}",
            percent_encode(query)
        );
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .context("Wikipedia API GET")?;
        if !resp.status().is_success() {
            bail!("Wikipedia API returned HTTP {}", resp.status());
        }
        let body = resp.text().await.context("read Wikipedia API JSON")?;
        parse_wikipedia_json(&body, host)
    }

    async fn search_hn_algolia(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<Vec<SearchResultItem>> {
        let hits_per_page = max_results.clamp(8, 15);
        let url = format!(
            "https://hn.algolia.com/api/v1/search?query={}&hitsPerPage={hits_per_page}",
            percent_encode(query)
        );
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .context("Hacker News Algolia API GET")?;
        if !resp.status().is_success() {
            bail!("HN Algolia API returned HTTP {}", resp.status());
        }
        let body = resp.text().await.context("read HN Algolia JSON")?;
        parse_hn_algolia_json(&body)
    }

    async fn search_arxiv_atom(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<Vec<SearchResultItem>> {
        let limit = max_results.clamp(6, 15);
        let url = format!(
            "https://export.arxiv.org/api/query?search_query=all:{}&start=0&max_results={limit}",
            percent_encode(query)
        );
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(12))
            .send()
            .await
            .context("arXiv Atom API GET")?;
        if !resp.status().is_success() {
            bail!("arXiv Atom API returned HTTP {}", resp.status());
        }
        let xml = resp.text().await.context("read arXiv Atom XML")?;
        Ok(parse_arxiv_atom_xml(&xml))
    }

    /// Validates, filters ad/redirect noise, deduplicates, and caps search result candidates.
    fn sanitize_search_results(
        &self,
        items: Vec<SearchResultItem>,
        max_results: usize,
    ) -> Vec<SearchResultItem> {
        let cap = max_results.clamp(1, 15);
        let mut out = Vec::with_capacity(cap.min(items.len()));
        let mut seen = HashSet::new();

        for mut item in items {
            item.title = collapse_whitespace(&item.title);
            item.snippet = collapse_whitespace(&item.snippet);
            item.url = item.url.trim().to_string();

            if item.title.is_empty() || item.url.is_empty() {
                continue;
            }
            let Ok(valid_url) = self.validate_url(&item.url) else {
                continue;
            };
            if is_search_engine_noise_url(&valid_url) {
                continue;
            }
            let norm = normalize_url_for_dedup(&valid_url);
            if !seen.insert(norm) {
                continue;
            }
            item.domain = extract_domain(&valid_url);
            item.url = valid_url;
            out.push(item);
            if out.len() >= cap {
                break;
            }
        }
        out
    }

    /// Autonomous silent web-surfing session: visits a seed page, reads top items, and optionally
    /// hops to 1 interesting link while never touching host UI.
    pub async fn silent_surf_session(&self, preferred_url: Option<&str>) -> Result<SurfingDiscovery> {
        let seed_url = if let Some(u) = preferred_url {
            u.to_string()
        } else if !self.config.seed_urls.is_empty() {
            let idx = (chrono::Utc::now().timestamp().unsigned_abs() as usize)
                % self.config.seed_urls.len();
            self.config.seed_urls[idx].clone()
        } else {
            "https://news.ycombinator.com/".to_string()
        };

        let mut visited = Vec::new();
        let first = self.navigate_and_extract(&seed_url).await?;
        let first_title = first.title.clone();
        let candidate_hop = first
            .links
            .iter()
            .find(|l| {
                l.text.len() >= 12 && l.href != first.url && self.validate_url(&l.href).is_ok()
            })
            .cloned();
        visited.push(first);

        if let Some(hop) = candidate_hop
            && let Ok(second) = self.navigate_and_extract(&hop.href).await
        {
            visited.push(second);
        }

        let summary = if visited.len() >= 2 {
            format!(
                "静默冲浪逛了「{}」，顺手点看了「{}」({}): {}",
                first_title,
                visited[1].title,
                visited[1].url,
                visited[1].text_excerpt.chars().take(180).collect::<String>()
            )
        } else {
            format!(
                "静默冲浪看了「{}」({}): {}",
                first_title,
                visited[0].url,
                visited[0].text_excerpt.chars().take(180).collect::<String>()
            )
        };

        Ok(SurfingDiscovery {
            seed_url,
            visited_pages: visited,
            highlight_summary: summary,
        })
    }

    async fn navigate_via_http_fallback(&self, url: &str) -> Result<PageDigest> {
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .context("HTTP GET fallback")?;
        let final_url = resp.url().to_string();
        let html = resp.text().await.context("read HTTP body")?;
        Ok(parse_html_digest(&final_url, &html))
    }

    pub async fn shutdown(&self) {
        let mut guard = self.chrome.lock().await;
        if let Some(mut mc) = guard.take() {
            let _ = mc.child.kill().await;
        }
    }
}

#[async_trait]
impl LimbCapability for SilentHeadlessBrowser {
    fn limb_id(&self) -> &'static str {
        "headless_browser"
    }

    fn estimated_stamina_cost(&self, _req: &LimbCallRequest) -> f32 {
        0.6
    }

    fn risk_level(&self, _req: &LimbCallRequest) -> LimbRiskLevel {
        LimbRiskLevel::Safe
    }

    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        let start = std::time::Instant::now();
        let res_str = match req.tool_name.as_str() {
            "headless_search" => {
                let query = req
                    .args
                    .get("query")
                    .and_then(|v| v.as_str())
                    .context("missing `query`")?;
                let max_results = req
                    .args
                    .get("max_results")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize)
                    .unwrap_or(8);
                let engine = req
                    .args
                    .get("engine")
                    .and_then(|v| v.as_str())
                    .map(SearchEngine::from_str_lossy)
                    .unwrap_or(SearchEngine::Auto);
                let resp = self.search_web(query, max_results, engine).await?;
                serde_json::to_string_pretty(&resp)?
            }
            "headless_browse" => {
                let url = req
                    .args
                    .get("url")
                    .and_then(|v| v.as_str())
                    .context("missing `url`")?;
                let digest = self.navigate_and_extract(url).await?;
                serde_json::to_string_pretty(&digest)?
            }
            "headless_click" => {
                let url = req
                    .args
                    .get("url")
                    .and_then(|v| v.as_str())
                    .context("missing `url`")?;
                let selector = req
                    .args
                    .get("selector")
                    .and_then(|v| v.as_str())
                    .context("missing `selector`")?;
                let digest = self.click_selector(url, selector).await?;
                serde_json::to_string_pretty(&digest)?
            }
            "headless_screenshot" => {
                let url = req
                    .args
                    .get("url")
                    .and_then(|v| v.as_str())
                    .context("missing `url`")?;
                let b64 = self.capture_screenshot_base64(url).await?;
                serde_json::json!({ "url": url, "mime_type": "image/png", "base64_len": b64.len() })
                    .to_string()
            }
            "headless_surf" => {
                let url = req.args.get("url").and_then(|v| v.as_str());
                let disc = self.silent_surf_session(url).await?;
                serde_json::to_string_pretty(&disc)?
            }
            _ => {
                let url = req.args.get("url").and_then(|v| v.as_str());
                let disc = self.silent_surf_session(url).await?;
                serde_json::to_string_pretty(&disc)?
            }
        };

        Ok(LimbCallResult {
            limb_name: self.limb_id().to_string(),
            tool_name: req.tool_name,
            success: true,
            stdout: res_str,
            stderr: String::new(),
            stamina_cost: 0.6,
            duration_ms: start.elapsed().as_millis() as u64,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }
}

async fn cdp_call<S>(
    ws: &mut S,
    id: u64,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value>
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error>
        + futures_util::Stream<
            Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>,
        > + Unpin,
{
    let payload = serde_json::json!({
        "id": id,
        "method": method,
        "params": params
    });
    ws.send(Message::Text(payload.to_string().into())).await?;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            bail!("CDP method `{method}` timed out");
        }
        let next_msg = tokio::time::timeout(remaining, ws.next()).await?;
        match next_msg {
            Some(Ok(Message::Text(txt))) => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt)
                    && val.get("id").and_then(|v| v.as_u64()) == Some(id)
                {
                    if let Some(err) = val.get("error") {
                        bail!("CDP `{method}` error: {err}");
                    }
                    return Ok(val);
                }
            }
            Some(Ok(Message::Close(_))) | None => bail!("CDP websocket closed during `{method}`"),
            _ => continue,
        }
    }
}

// ---------------------------------------------------------------------------
// URL Encoding / Decoding, Redirect Unwrapping & Hygiene Helpers
// ---------------------------------------------------------------------------

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    for &b in input.as_bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        vals.push(v);
    }

    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let (chunks, remainder) = vals.as_chunks::<4>();
    for c in chunks {
        out.push((c[0] << 2) | (c[1] >> 4));
        out.push(((c[1] & 0x0f) << 4) | (c[2] >> 2));
        out.push(((c[2] & 0x03) << 6) | c[3]);
    }
    match remainder {
        [] => {}
        [a, b] => {
            out.push((a << 2) | (b >> 4));
        }
        [a, b, c] => {
            out.push((a << 2) | (b >> 4));
            out.push(((b & 0x0f) << 4) | (c >> 2));
        }
        _ => return None,
    }
    Some(out)
}

fn find_query_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let query = url.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(v);
        }
    }
    None
}

fn decode_bing_redirect_url(raw: &str) -> String {
    let unescaped = decode_html_entities(raw.trim());
    let lower = unescaped.to_ascii_lowercase();
    let is_bing_ck = lower.contains("bing.com/ck/a") || lower.starts_with("/ck/a?");
    if !is_bing_ck {
        return unescaped;
    }

    if let Some(raw_u) = find_query_param(&unescaped, "u") {
        let decoded_u = percent_decode(raw_u);
        if let Some(payload) = decoded_u.strip_prefix("a1")
            && let Some(bytes) = decode_base64url(payload)
            && let Ok(target) = String::from_utf8(bytes)
        {
            let target = target.trim();
            if target.starts_with("http://") || target.starts_with("https://") {
                return target.to_string();
            }
        }
    }
    unescaped
}

fn decode_ddg_redirect_url(raw: &str) -> String {
    let unescaped = decode_html_entities(raw.trim());
    if let Some(uddg) = find_query_param(&unescaped, "uddg") {
        let decoded = percent_decode(uddg);
        let decoded = decoded.trim();
        if decoded.starts_with("http://") || decoded.starts_with("https://") {
            return decoded.to_string();
        }
    }
    if unescaped.starts_with("//") {
        return format!("https:{unescaped}");
    }
    unescaped
}

fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c as u32,
            0x3040..=0x309F // Hiragana
                | 0x30A0..=0x30FF // Katakana
                | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
                | 0x4E00..=0x9FFF // CJK Unified Ideographs
                | 0xAC00..=0xD7AF // Hangul Syllables
                | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        )
    })
}

fn extract_raw_host(lower_url: &str) -> &str {
    let without_scheme = lower_url
        .strip_prefix("https://")
        .or_else(|| lower_url.strip_prefix("http://"))
        .unwrap_or(lower_url);
    let authority = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    }
}

fn extract_domain(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    let host = extract_raw_host(&lower);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

fn is_search_engine_noise_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let host = extract_raw_host(&lower);
    let without_scheme = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let path_and_query = without_scheme
        .find('/')
        .map(|i| &without_scheme[i..])
        .unwrap_or("/");

    if host == "googleadservices.com"
        || host.ends_with(".googleadservices.com")
        || host == "doubleclick.net"
        || host.ends_with(".doubleclick.net")
        || host == "e.baidu.com"
        || host == "pos.baidu.com"
        || host == "cpro.baidu.com"
    {
        return true;
    }

    if (host == "bing.com" || host.ends_with(".bing.com"))
        && (path_and_query.starts_with("/aclick")
            || path_and_query.starts_with("/aclk")
            || path_and_query.starts_with("/ck/a")
            || path_and_query.starts_with("/search?")
            || path_and_query.starts_with("/fd/"))
    {
        return true;
    }

    if (host == "baidu.com" || host.ends_with(".baidu.com"))
        && (path_and_query.starts_with("/baidu.php") || path_and_query.starts_with("/s?"))
    {
        return true;
    }

    if (host == "google.com" || host.ends_with(".google.com"))
        && (path_and_query.starts_with("/aclk")
            || path_and_query.starts_with("/search?")
            || path_and_query.starts_with("/url?"))
    {
        return true;
    }

    if (host == "duckduckgo.com" || host.ends_with(".duckduckgo.com"))
        && (path_and_query.starts_with("/y.js")
            || path_and_query.starts_with("/l/?")
            || path_and_query.starts_with("/html/"))
    {
        return true;
    }

    false
}

fn normalize_url_for_dedup(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let rest = without_fragment
        .strip_prefix("https://")
        .or_else(|| without_fragment.strip_prefix("http://"))
        .or_else(|| without_fragment.strip_prefix("HTTPS://"))
        .or_else(|| without_fragment.strip_prefix("HTTP://"))
        .unwrap_or(without_fragment);

    let (host_part, tail) = match rest.find(['/', '?']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let lower_host = host_part.to_ascii_lowercase();
    let host_no_www = lower_host.strip_prefix("www.").unwrap_or(&lower_host);
    let clean_tail = if tail.contains('?') {
        tail.to_string()
    } else {
        tail.trim_end_matches('/').to_string()
    };
    format!("{host_no_www}{clean_tail}")
}

// ---------------------------------------------------------------------------
// HTML / XML / JSON Search Parsers & Page Digest
// ---------------------------------------------------------------------------

fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some(" ".to_string()),
        "mdash" => Some("—".to_string()),
        "ndash" => Some("–".to_string()),
        "hellip" => Some("…".to_string()),
        "middot" => Some("·".to_string()),
        "copy" => Some("©".to_string()),
        "laquo" => Some("«".to_string()),
        "raquo" => Some("»".to_string()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
        }
        _ if entity.starts_with('#') => entity[1..]
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string()),
        _ => None,
    }
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(rel_semi) = input[i..].find(';')
            && rel_semi > 1
            && rel_semi <= 12
        {
            let entity = &input[i + 1..i + rel_semi];
            if let Some(decoded) = decode_single_entity(entity) {
                out.push_str(&decoded);
                i += rel_semi + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_ignored_html_blocks(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if lower[i..].starts_with("<!--") {
                if let Some(end) = lower[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                } else {
                    break;
                }
                out.push(' ');
                continue;
            }

            let mut matched_tag: Option<&str> = None;
            for tag in ["script", "style", "noscript"] {
                let prefix_len = 1 + tag.len();
                if lower[i + 1..].starts_with(tag) {
                    let next_b = bytes.get(i + prefix_len).copied();
                    if matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
                        matched_tag = Some(tag);
                        break;
                    }
                }
            }

            if let Some(tag) = matched_tag {
                if let Some(open_end_rel) = lower[i..].find('>') {
                    let open_end = i + open_end_rel;
                    let is_self_closing = lower[i..open_end].trim_end().ends_with('/');
                    if is_self_closing {
                        i = open_end + 1;
                        out.push(' ');
                        continue;
                    }
                    let close_needle = format!("</{tag}");
                    let mut search_from = open_end + 1;
                    let mut closed_at = None;
                    while let Some(rel) = lower[search_from..].find(&close_needle) {
                        let candidate = search_from + rel;
                        let after = candidate + close_needle.len();
                        let next_b = bytes.get(after).copied();
                        if matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>')) {
                            closed_at = match lower[after..].find('>') {
                                Some(gt_rel) => Some(after + gt_rel + 1),
                                None => Some(bytes.len()),
                            };
                            break;
                        }
                        search_from = after;
                    }
                    i = closed_at.unwrap_or(bytes.len());
                    out.push(' ');
                    continue;
                } else {
                    break;
                }
            }

            out.push('<');
            i += 1;
        } else {
            let next_lt = bytes[i..]
                .iter()
                .position(|&b| b == b'<')
                .map(|rel| i + rel)
                .unwrap_or(bytes.len());
            out.push_str(&html[i..next_lt]);
            i = next_lt;
        }
    }

    out
}

fn is_block_tag_name(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "br"
            | "li"
            | "ul"
            | "ol"
            | "tr"
            | "td"
            | "th"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "main"
            | "header"
            | "footer"
            | "nav"
            | "aside"
            | "blockquote"
            | "pre"
            | "hr"
            | "dt"
            | "dd"
            | "title"
            | "caption"
    )
}

fn html_fragment_to_text(fragment: &str) -> String {
    let stripped = strip_ignored_html_blocks(fragment);
    let mut raw_text = String::with_capacity(stripped.len().min(8192));
    let bytes = stripped.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(gt_rel) = stripped[i..].find('>') {
                let tag_inner = stripped[i + 1..i + gt_rel].trim();
                let tag_name = tag_inner
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if is_block_tag_name(&tag_name) && !raw_text.ends_with(' ') {
                    raw_text.push(' ');
                }
                i += gt_rel + 1;
                continue;
            } else {
                break;
            }
        }
        let next_lt = bytes[i..]
            .iter()
            .position(|&b| b == b'<')
            .map(|rel| i + rel)
            .unwrap_or(bytes.len());
        raw_text.push_str(&stripped[i..next_lt]);
        i = next_lt;
    }

    collapse_whitespace(&decode_html_entities(&raw_text))
}

fn extract_html_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let needle = attr_name.to_ascii_lowercase();
    let mut search = 0;

    while let Some(rel) = lower[search..].find(&needle) {
        let start = search + rel;
        let boundary_ok = start == 0
            || matches!(
                bytes[start - 1],
                b' ' | b'\t' | b'\r' | b'\n' | b'<' | b'/'
            );
        let mut cursor = start + needle.len();
        if boundary_ok {
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor >= bytes.len() {
                    return None;
                }
                let val_slice = if bytes[cursor] == b'"' || bytes[cursor] == b'\'' {
                    let quote = bytes[cursor] as char;
                    let val_start = cursor + 1;
                    let end_rel = tag[val_start..].find(quote)?;
                    &tag[val_start..val_start + end_rel]
                } else {
                    let val_start = cursor;
                    let end_rel = tag[val_start..]
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(tag.len() - val_start);
                    &tag[val_start..val_start + end_rel]
                };
                return Some(decode_html_entities(val_slice));
            }
        }
        search = start + needle.len();
    }
    None
}

fn find_tag_inner<'a>(html: &'a str, tag: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}");
    let mut search = 0;

    while let Some(rel) = lower[search..].find(&open_prefix) {
        let start = search + rel;
        let after = start + open_prefix.len();
        if matches!(
            bytes.get(after).copied(),
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
        ) {
            let gt_rel = lower[after..].find('>')?;
            let content_start = after + gt_rel + 1;
            if let Some(close_rel) = lower[content_start..].find(&close_tag) {
                return Some(&html[content_start..content_start + close_rel]);
            }
            return None;
        }
        search = after;
    }
    None
}

fn parse_duckduckgo_html(html: &str) -> Vec<SearchResultItem> {
    let lower = html.to_ascii_lowercase();
    let mut results = Vec::new();
    let mut cursor = 0;

    while let Some(rel) = lower[cursor..].find("result__a") {
        let marker_pos = cursor + rel;
        // Locate enclosing `<a ...>` opening tag before `result__a`
        let open_a = match lower[..marker_pos].rfind("<a") {
            Some(pos) if marker_pos - pos <= 300 => pos,
            _ => {
                cursor = marker_pos + 9;
                continue;
            }
        };
        let open_end = match lower[open_a..].find('>') {
            Some(r) => open_a + r,
            None => break,
        };
        let open_tag = &html[open_a..=open_end];

        // Skip sponsored ad blocks (`result--ad`)
        let lookback_start = open_a.saturating_sub(450);
        let prefix_ctx = &lower[lookback_start..open_a];
        if let Some(res_div_rel) = prefix_ctx.rfind("class=\"result") {
            let div_snippet = &prefix_ctx[res_div_rel..];
            if div_snippet.contains("result--ad") {
                cursor = open_end + 1;
                continue;
            }
        }

        let close_a = match lower[open_end + 1..].find("</a>") {
            Some(r) => open_end + 1 + r,
            None => {
                cursor = open_end + 1;
                continue;
            }
        };

        let title = html_fragment_to_text(&html[open_end + 1..close_a]);
        let raw_href = extract_html_attr(open_tag, "href").unwrap_or_default();
        let url = decode_ddg_redirect_url(&raw_href);

        // Search forward up to the next `result__a` (or 2500 bytes) for `result__snippet`
        let search_limit = lower[close_a + 4..]
            .find("result__a")
            .map(|r| close_a + 4 + r)
            .unwrap_or(html.len())
            .min(close_a + 4 + 2500);
        let tail_lower = &lower[close_a + 4..search_limit];
        let mut snippet = String::new();
        if let Some(snip_rel) = tail_lower.find("result__snippet") {
            let snip_marker = close_a + 4 + snip_rel;
            if let Some(snip_open_end_rel) = lower[snip_marker..search_limit].find('>') {
                let snip_content_start = snip_marker + snip_open_end_rel + 1;
                let snip_slice_lower = &lower[snip_content_start..search_limit];
                let end_candidates = [
                    snip_slice_lower.find("</a>"),
                    snip_slice_lower.find("</div>"),
                    snip_slice_lower.find("</span>"),
                    snip_slice_lower.find("</p>"),
                ];
                if let Some(snip_end_rel) = end_candidates.into_iter().flatten().min() {
                    snippet = html_fragment_to_text(
                        &html[snip_content_start..snip_content_start + snip_end_rel],
                    );
                }
            }
        }

        if !title.is_empty() && !url.is_empty() {
            let domain = extract_domain(&url);
            results.push(SearchResultItem {
                title,
                url,
                snippet,
                domain,
                source: "duckduckgo".to_string(),
            });
        }

        cursor = close_a + 4;
    }

    results
}

fn parse_bing_html(html: &str) -> Vec<SearchResultItem> {
    let lower = html.to_ascii_lowercase();
    let mut results = Vec::new();
    let mut starts = Vec::new();
    let mut scan = 0;

    while let Some(rel) = lower[scan..].find("<li") {
        let pos = scan + rel;
        let Some(gt_rel) = lower[pos..].find('>') else {
            break;
        };
        let tag = &html[pos..=pos + gt_rel];
        if let Some(class_val) = extract_html_attr(tag, "class") {
            let classes: Vec<&str> = class_val.split_whitespace().collect();
            if classes.iter().any(|c| c.eq_ignore_ascii_case("b_algo"))
                && !classes.iter().any(|c| c.eq_ignore_ascii_case("b_ad"))
            {
                starts.push(pos);
            }
        }
        scan = pos + gt_rel + 1;
    }

    for (idx, &start) in starts.iter().enumerate() {
        let next_algo = starts.get(idx + 1).copied().unwrap_or(html.len());
        let block_end = lower[start + 3..next_algo]
            .find("</ol>")
            .map(|r| start + 3 + r)
            .unwrap_or(next_algo);
        let block = &html[start..block_end];
        let block_lower = &lower[start..block_end];

        // Extract title & URL from <h2><a ...>...</a></h2> (or fallback to first <a>)
        let title_region = find_tag_inner(block, "h2").unwrap_or(block);
        let title_region_lower = title_region.to_ascii_lowercase();
        let Some(a_rel) = title_region_lower.find("<a") else {
            continue;
        };
        let Some(a_gt_rel) = title_region_lower[a_rel..].find('>') else {
            continue;
        };
        let a_tag = &title_region[a_rel..=a_rel + a_gt_rel];
        let a_content_start = a_rel + a_gt_rel + 1;
        let Some(a_close_rel) = title_region_lower[a_content_start..].find("</a>") else {
            continue;
        };

        let raw_href = extract_html_attr(a_tag, "href").unwrap_or_default();
        let url = decode_bing_redirect_url(&raw_href);
        let title = html_fragment_to_text(
            &title_region[a_content_start..a_content_start + a_close_rel],
        );

        // Extract snippet from .b_caption <p> or first <p>
        let snippet_scope = if let Some(cap_rel) = block_lower.find("b_caption") {
            &block[cap_rel..]
        } else {
            block
        };
        let snippet = find_tag_inner(snippet_scope, "p")
            .or_else(|| find_tag_inner(block, "p"))
            .map(html_fragment_to_text)
            .unwrap_or_default();

        if !title.is_empty() && !url.is_empty() {
            let domain = extract_domain(&url);
            results.push(SearchResultItem {
                title,
                url,
                snippet,
                domain,
                source: "bing".to_string(),
            });
        }
    }

    results
}

fn parse_wikipedia_json(body: &str, host: &str) -> Result<Vec<SearchResultItem>> {
    let val: serde_json::Value =
        serde_json::from_str(body).context("parse Wikipedia search JSON")?;
    let Some(arr) = val.pointer("/query/search").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(title) = entry.get("title").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = title.trim();
        if title.is_empty() {
            continue;
        }
        let slug = percent_encode(&title.replace(' ', "_"));
        let url = format!("https://{host}/wiki/{slug}");
        let raw_snippet = entry
            .get("snippet")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let snippet = html_fragment_to_text(raw_snippet);
        out.push(SearchResultItem {
            title: title.to_string(),
            url,
            snippet,
            domain: host.to_string(),
            source: "wikipedia".to_string(),
        });
    }
    Ok(out)
}

fn parse_hn_algolia_json(body: &str) -> Result<Vec<SearchResultItem>> {
    let val: serde_json::Value =
        serde_json::from_str(body).context("parse HN Algolia JSON")?;
    let Some(hits) = val.get("hits").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::with_capacity(hits.len());
    for hit in hits {
        let title = hit
            .get("title")
            .and_then(|v| v.as_str())
            .or_else(|| hit.get("story_title").and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim();
        if title.is_empty() {
            continue;
        }

        let object_id = hit
            .get("objectID")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();

        let direct_url = hit
            .get("url")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"));
        let url = match direct_url {
            Some(u) => u.to_string(),
            None if !object_id.is_empty() => {
                format!("https://news.ycombinator.com/item?id={object_id}")
            }
            None => continue,
        };

        let story_text = hit
            .get("story_text")
            .and_then(|v| v.as_str())
            .map(html_fragment_to_text)
            .unwrap_or_default();
        let snippet = if !story_text.is_empty() {
            story_text.chars().take(320).collect()
        } else {
            let author = hit
                .get("author")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            let points = hit.get("points").and_then(|v| v.as_u64()).unwrap_or(0);
            let comments = hit
                .get("num_comments")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            format!("Hacker News ({points} points, {comments} comments, by {author})")
        };

        let domain = extract_domain(&url);
        out.push(SearchResultItem {
            title: title.to_string(),
            url,
            snippet,
            domain,
            source: "hacker_news".to_string(),
        });
    }
    Ok(out)
}

fn parse_arxiv_atom_xml(xml: &str) -> Vec<SearchResultItem> {
    let lower = xml.to_ascii_lowercase();
    let mut results = Vec::new();
    let mut cursor = 0;

    while let Some(rel) = lower[cursor..].find("<entry") {
        let entry_start = cursor + rel;
        let after = entry_start + 6;
        if !matches!(
            lower.as_bytes().get(after).copied(),
            Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            cursor = after;
            continue;
        }
        let Some(gt_rel) = lower[after..].find('>') else {
            break;
        };
        let body_start = after + gt_rel + 1;
        let Some(close_rel) = lower[body_start..].find("</entry>") else {
            break;
        };
        let entry_body = &xml[body_start..body_start + close_rel];

        let title = find_tag_inner(entry_body, "title")
            .map(|t| collapse_whitespace(&decode_html_entities(t)))
            .unwrap_or_default();
        let url = find_tag_inner(entry_body, "id")
            .map(|u| decode_html_entities(u).trim().to_string())
            .unwrap_or_default();
        let snippet = find_tag_inner(entry_body, "summary")
            .map(|s| {
                collapse_whitespace(&decode_html_entities(s))
                    .chars()
                    .take(400)
                    .collect::<String>()
            })
            .unwrap_or_default();

        if !title.is_empty() && !url.is_empty() {
            let domain = extract_domain(&url);
            results.push(SearchResultItem {
                title,
                url,
                snippet,
                domain,
                source: "arxiv".to_string(),
            });
        }

        cursor = body_start + close_rel + 8;
    }

    results
}

/// Lightweight HTML parser fallback when headless Chrome is unavailable.
pub fn parse_html_digest(url: &str, html: &str) -> PageDigest {
    let cleaned_html = strip_ignored_html_blocks(html);

    let title = find_tag_inner(&cleaned_html, "title")
        .or_else(|| find_tag_inner(html, "title"))
        .map(html_fragment_to_text)
        .unwrap_or_default();

    let text_excerpt: String = html_fragment_to_text(&cleaned_html)
        .chars()
        .take(MAX_EXCERPT_CHARS)
        .collect();

    // Extract clickable http/https links from cleaned HTML
    let mut links = Vec::new();
    let mut seen_hrefs = HashSet::new();
    let lower = cleaned_html.to_ascii_lowercase();
    let mut cursor = 0;

    while let Some(rel) = lower[cursor..].find("<a") {
        let a_start = cursor + rel;
        let after = a_start + 2;
        if !matches!(
            lower.as_bytes().get(after).copied(),
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'>')
        ) {
            cursor = after;
            continue;
        }
        let Some(gt_rel) = lower[after..].find('>') else {
            break;
        };
        let open_end = after + gt_rel;
        let open_tag = &cleaned_html[a_start..=open_end];
        let close_pos = lower[open_end + 1..]
            .find("</a>")
            .map(|r| open_end + 1 + r);

        if let Some(href) = extract_html_attr(open_tag, "href") {
            let href = href.trim().to_string();
            let href_lower = href.to_ascii_lowercase();
            if (href_lower.starts_with("http://") || href_lower.starts_with("https://"))
                && seen_hrefs.insert(href.clone())
            {
                let link_text = close_pos
                    .map(|end| html_fragment_to_text(&cleaned_html[open_end + 1..end]))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| href.clone());
                if !link_text.is_empty() && links.len() < MAX_PAGE_LINKS {
                    links.push(PageLink {
                        text: link_text.chars().take(120).collect(),
                        href,
                    });
                }
            }
        }

        cursor = close_pos.map(|p| p + 4).unwrap_or(open_end + 1);
        if links.len() >= MAX_PAGE_LINKS {
            break;
        }
    }

    PageDigest {
        url: url.to_string(),
        title,
        text_excerpt,
        links,
        backend: "http_html_fallback".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_percent_encode_decode_ascii_and_cjk() {
        let input = "Rust 异步编程 & C++ 2026?a=1/b";
        let encoded = percent_encode(input);
        assert!(encoded.contains("%E5%BC%82%E6%AD%A5%E7%BC%96%E7%A8%8B"));
        assert!(encoded.contains("Rust%20"));
        assert!(!encoded.contains(' '));
        assert!(!encoded.contains('&'));
        assert_eq!(percent_decode(&encoded), input);
        // Invalid percent sequences are preserved safely
        assert_eq!(percent_decode("100% legit %ZZ"), "100% legit %ZZ");
    }

    #[test]
    fn test_decode_bing_redirect_url_base64url() {
        // "https://www.rust-lang.org/learn" -> base64url: aHR0cHM6Ly93d3cucnVzdC1sYW5nLm9yZy9sZWFybg
        let bing_url = "https://www.bing.com/ck/a?!&&p=abc123&ptn=3&ver=2&u=a1aHR0cHM6Ly93d3cucnVzdC1sYW5nLm9yZy9sZWFybg&ntb=1";
        assert_eq!(
            decode_bing_redirect_url(bing_url),
            "https://www.rust-lang.org/learn"
        );

        // HTML-escaped &amp; and Chinese UTF-8 URL with base64url chars
        // "https://zh.wikipedia.org/wiki/人工智能"
        // UTF-8 bytes of "https://zh.wikipedia.org/wiki/人工智能":
        let raw_target = "https://zh.wikipedia.org/wiki/人工智能";
        // Encode via known base64url:
        let b64url = "aHR0cHM6Ly96aC53aWtpcGVkaWEub3JnL3dpa2kv5Lq65bel5pm66IO9";
        let bing_cjk = format!("https://cn.bing.com/ck/a?!&amp;&amp;u=a1{b64url}&amp;ntb=1");
        assert_eq!(decode_bing_redirect_url(&bing_cjk), raw_target);

        // Non-redirect URL passes through unchanged
        assert_eq!(
            decode_bing_redirect_url("https://docs.rs/tokio"),
            "https://docs.rs/tokio"
        );
    }

    #[test]
    fn test_decode_ddg_redirect_url() {
        let ddg = "//duckduckgo.com/l/?uddg=https%3A%2F%2Fdocs.rs%2Freqwest%2Flatest&amp;rut=deadbeef";
        assert_eq!(
            decode_ddg_redirect_url(ddg),
            "https://docs.rs/reqwest/latest"
        );

        let ddg_abs = "https://duckduckgo.com/l/?kh=-1&uddg=https%3A%2F%2Fexample.com%2F%E4%B8%AD%E6%96%87";
        assert_eq!(
            decode_ddg_redirect_url(ddg_abs),
            "https://example.com/中文"
        );

        assert_eq!(
            decode_ddg_redirect_url("//example.org/page"),
            "https://example.org/page"
        );
    }

    #[test]
    fn test_parse_duckduckgo_html() {
        let sample = r#"
        <html><body>
          <div class="result result--ad result--ad--small">
            <div class="links_main result__body">
              <a class="result__a" href="https://duckduckgo.com/y.js?ad_domain=spam.example">Buy Now Ad</a>
              <a class="result__snippet">Sponsored ad copy</a>
            </div>
          </div>
          <div class="result results_links results_links_deep web-result">
            <div class="links_main links_deep result__body">
              <h2 class="result__title">
                <a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.org%2F&amp;rut=123">Rust &amp; Friends</a>
              </h2>
              <a class="result__snippet" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.org%2F">A language empowering everyone to build <b>reli</b>able software &amp; systems.</a>
            </div>
          </div>
          <div class="result results_links web-result">
            <h2 class="result__title">
              <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Ftokio.rs%2F&amp;rut=456">Tokio Runtime</a>
            </h2>
            <div class="result__snippet">An asynchronous runtime for &#39;Rust&#39;.</div>
          </div>
        </body></html>
        "#;

        let items = parse_duckduckgo_html(sample);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Rust & Friends");
        assert_eq!(items[0].url, "https://www.rust-lang.org/");
        assert_eq!(
            items[0].snippet,
            "A language empowering everyone to build reliable software & systems."
        );
        assert_eq!(items[0].domain, "rust-lang.org");
        assert_eq!(items[0].source, "duckduckgo");

        assert_eq!(items[1].title, "Tokio Runtime");
        assert_eq!(items[1].url, "https://tokio.rs/");
        assert_eq!(items[1].snippet, "An asynchronous runtime for 'Rust'.");
        assert_eq!(items[1].domain, "tokio.rs");
    }

    #[test]
    fn test_parse_bing_html() {
        let sample = r#"
        <html><body><ol id="b_results">
          <li class="b_ad">
            <h2><a href="https://www.bing.com/aclick?ld=xyz">Sponsored Result</a></h2>
          </li>
          <li class="b_algo">
            <h2><a target="_blank" href="https://www.bing.com/ck/a?!&amp;&amp;u=a1aHR0cHM6Ly93d3cucnVzdC1sYW5nLm9yZy8&amp;ntb=1">Rust <strong>Programming</strong> Language</a></h2>
            <div class="b_caption">
              <p class="b_lineclamp2">Empowering everyone to build <strong>reliable</strong> &amp; efficient software.</p>
            </div>
          </li>
          <li class="b_algo b_vtl_deeplinks">
            <h2><a href="https://serde.rs/">Serde Serialization</a></h2>
            <div class="b_deep"><ul><li><a href="https://serde.rs/derive.html">Derive</a></li></ul></div>
            <div class="b_caption"><p>A framework for serializing &amp; deserializing Rust data structures.</p></div>
          </li>
        </ol></body></html>
        "#;

        let items = parse_bing_html(sample);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Rust Programming Language");
        assert_eq!(items[0].url, "https://www.rust-lang.org/");
        assert_eq!(
            items[0].snippet,
            "Empowering everyone to build reliable & efficient software."
        );
        assert_eq!(items[0].domain, "rust-lang.org");
        assert_eq!(items[0].source, "bing");

        assert_eq!(items[1].title, "Serde Serialization");
        assert_eq!(items[1].url, "https://serde.rs/");
        assert_eq!(
            items[1].snippet,
            "A framework for serializing & deserializing Rust data structures."
        );
    }

    #[test]
    fn test_parse_wikipedia_json() {
        let json = r#"{
          "query": {
            "search": [
              {
                "title": "Rust (programming language)",
                "snippet": "Rust is a <span class=\"searchmatch\">general-purpose</span> language emphasizing &quot;safety&quot; &amp; speed."
              },
              {
                "title": "人工智能",
                "snippet": "人工智能是计算机科学的一个分支。"
              }
            ]
          }
        }"#;

        let items = parse_wikipedia_json(json, "en.wikipedia.org").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Rust (programming language)");
        assert_eq!(
            items[0].url,
            "https://en.wikipedia.org/wiki/Rust_%28programming_language%29"
        );
        assert_eq!(
            items[0].snippet,
            "Rust is a general-purpose language emphasizing \"safety\" & speed."
        );
        assert_eq!(items[0].domain, "en.wikipedia.org");
        assert_eq!(items[0].source, "wikipedia");
        assert!(items[1].url.contains("en.wikipedia.org/wiki/%E4%BA%BA%E5%B7%A5"));
    }

    #[test]
    fn test_parse_hn_algolia_json() {
        let json = r#"{
          "hits": [
            {
              "objectID": "400001",
              "title": "Rust 2024 Edition Released",
              "url": "https://blog.rust-lang.org/2024-edition",
              "author": "alice",
              "points": 512,
              "num_comments": 210
            },
            {
              "objectID": "400002",
              "title": "Ask HN: Favorite local AI tools?",
              "url": null,
              "story_text": "<p>What are your favorite <i>local</i> tools &amp; workflows?</p>",
              "author": "bob",
              "points": 90,
              "num_comments": 45
            }
          ]
        }"#;

        let items = parse_hn_algolia_json(json).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Rust 2024 Edition Released");
        assert_eq!(items[0].url, "https://blog.rust-lang.org/2024-edition");
        assert_eq!(items[0].domain, "blog.rust-lang.org");
        assert!(items[0].snippet.contains("512 points"));
        assert_eq!(items[0].source, "hacker_news");

        assert_eq!(items[1].title, "Ask HN: Favorite local AI tools?");
        assert_eq!(items[1].url, "https://news.ycombinator.com/item?id=400002");
        assert_eq!(items[1].snippet, "What are your favorite local tools & workflows?");
    }

    #[test]
    fn test_parse_arxiv_atom_xml() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
          <title>ArXiv Query: search_query=all:attention</title>
          <entry>
            <id>http://arxiv.org/abs/1706.03762v7</id>
            <title>  Attention Is All
              You Need &amp; More </title>
            <summary>
              The dominant sequence transduction models are based on &lt;complex&gt;
              recurrent or convolutional neural networks.
            </summary>
          </entry>
        </feed>"#;

        let items = parse_arxiv_atom_xml(xml);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Attention Is All You Need & More");
        assert_eq!(items[0].url, "http://arxiv.org/abs/1706.03762v7");
        assert_eq!(
            items[0].snippet,
            "The dominant sequence transduction models are based on <complex> recurrent or convolutional neural networks."
        );
        assert_eq!(items[0].domain, "arxiv.org");
        assert_eq!(items[0].source, "arxiv");
    }

    #[test]
    fn test_parse_html_digest_strips_script_style_and_decodes_entities() {
        let html = r#"<!DOCTYPE html>
        <html>
          <head>
            <TITLE>İstanbul &amp; Rust &#39;Guide&#39;</TITLE>
            <style type="text/css">
              body { color: red; font-family: "SECRET_CSS_NOISE"; }
            </style>
            <script>
              const secretJsNoise = "SHOULD_NOT_APPEAR";
              const fakeLink = '<a href="https://evil.example/from-script">Fake</a>';
            </script>
          </head>
          <body>
            <!-- hidden comment noise -->
            <noscript>ENABLE_JS_NOISE</noscript>
            <article>
              <h1>Hello &lt;World&gt;</h1>
              <p>Quotes: &quot;safe&quot;&nbsp;and&nbsp;fast!</p>
              <a href="https://example.com/docs?a=1&amp;b=2"><b>Read</b> Docs</a>
            </article>
            <SCRIPT type="module">console.log("MORE_JS_NOISE");</SCRIPT>
          </body>
        </html>"#;

        let digest = parse_html_digest("https://example.com/", html);
        assert_eq!(digest.backend, "http_html_fallback");
        assert_eq!(digest.title, "İstanbul & Rust 'Guide'");
        assert!(digest.text_excerpt.contains("Hello <World>"));
        assert!(digest.text_excerpt.contains("Quotes: \"safe\" and fast!"));
        assert!(!digest.text_excerpt.contains("SECRET_CSS_NOISE"));
        assert!(!digest.text_excerpt.contains("SHOULD_NOT_APPEAR"));
        assert!(!digest.text_excerpt.contains("MORE_JS_NOISE"));
        assert!(!digest.text_excerpt.contains("ENABLE_JS_NOISE"));
        assert!(!digest.text_excerpt.contains("hidden comment noise"));
        assert_eq!(digest.links.len(), 1);
        assert_eq!(digest.links[0].href, "https://example.com/docs?a=1&b=2");
        assert_eq!(digest.links[0].text, "Read Docs");
    }

    #[test]
    fn test_sanitize_search_results_hygiene_and_dedup() {
        let mut cfg = HeadlessBrowserConfig::default();
        cfg.blocked_domains.push("secretbank.com".to_string());
        let paths = PetPaths::from_root(std::env::temp_dir().join("pet-headless-test"));
        let browser = SilentHeadlessBrowser::new(paths, cfg);

        let candidates = vec![
            SearchResultItem {
                title: "Blocked Bank".into(),
                url: "https://login.secretbank.com/account".into(),
                snippet: "private".into(),
                domain: String::new(),
                source: "bing".into(),
            },
            SearchResultItem {
                title: "Loopback".into(),
                url: "http://127.0.0.1:8080/admin".into(),
                snippet: "local".into(),
                domain: String::new(),
                source: "bing".into(),
            },
            SearchResultItem {
                title: "Bing Ad".into(),
                url: "https://www.bing.com/aclick?ld=123".into(),
                snippet: "ad".into(),
                domain: String::new(),
                source: "bing".into(),
            },
            SearchResultItem {
                title: "Baidu Ad".into(),
                url: "https://www.baidu.com/baidu.php?url=xyz".into(),
                snippet: "ad".into(),
                domain: String::new(),
                source: "baidu".into(),
            },
            SearchResultItem {
                title: "Google Ad".into(),
                url: "https://www.google.com/aclk?sa=L".into(),
                snippet: "ad".into(),
                domain: String::new(),
                source: "google".into(),
            },
            SearchResultItem {
                title: "Rust Home".into(),
                url: "https://www.rust-lang.org/".into(),
                snippet: "first".into(),
                domain: String::new(),
                source: "bing".into(),
            },
            SearchResultItem {
                title: "Rust Home Duplicate".into(),
                url: "http://rust-lang.org#top".into(),
                snippet: "dupe".into(),
                domain: String::new(),
                source: "duckduckgo".into(),
            },
            SearchResultItem {
                title: "Tokio".into(),
                url: "https://tokio.rs/".into(),
                snippet: "async".into(),
                domain: String::new(),
                source: "duckduckgo".into(),
            },
        ];

        let sanitized = browser.sanitize_search_results(candidates, 8);
        assert_eq!(sanitized.len(), 2);
        assert_eq!(sanitized[0].url, "https://www.rust-lang.org/");
        assert_eq!(sanitized[0].domain, "rust-lang.org");
        assert_eq!(sanitized[1].url, "https://tokio.rs/");
        assert_eq!(sanitized[1].domain, "tokio.rs");
    }

    #[test]
    fn test_search_engine_serde_and_parsing() {
        assert_eq!(
            serde_json::from_str::<SearchEngine>("\"duckduckgo\"").unwrap(),
            SearchEngine::DuckDuckGo
        );
        assert_eq!(
            serde_json::from_str::<SearchEngine>("\"duck_duck_go\"").unwrap(),
            SearchEngine::DuckDuckGo
        );
        assert_eq!(
            serde_json::from_str::<SearchEngine>("\"hacker_news\"").unwrap(),
            SearchEngine::HackerNews
        );
        assert_eq!(SearchEngine::from_str_lossy("ddg"), SearchEngine::DuckDuckGo);
        assert_eq!(SearchEngine::from_str_lossy("arxiv"), SearchEngine::Arxiv);
        assert_eq!(SearchEngine::from_str_lossy("unknown"), SearchEngine::Auto);
    }
}
