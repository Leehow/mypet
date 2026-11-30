use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use pet_spine::{
    HeadlessBrowserConfig, LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel, PetPaths,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;

const EXTRACT_PAGE_JS: &str = r#"(function() {
  const title = document.title || '';
  const url = window.location.href || '';
  const body = document.body ? (document.body.innerText || '') : '';
  const cleanText = body.replace(/\s+/g, ' ').trim().slice(0, 3500);
  const links = [];
  const seen = new Set();
  for (const a of document.querySelectorAll('a[href]')) {
    const href = a.href;
    const text = (a.innerText || a.textContent || '').replace(/\s+/g, ' ').trim();
    if (!href || !href.startsWith('http') || text.length < 4 || seen.has(href)) continue;
    seen.add(href);
    links.push({ text: text.slice(0, 120), href });
    if (links.length >= 25) break;
  }
  return JSON.stringify({ title, url, text_excerpt: cleanText, links });
})()"#;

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
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .user_agent("CyberPet-Headless/0.1 (Macintosh; Apple Silicon)")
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
        let lower = trimmed.to_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            bail!("Blocked unsupported URL scheme (only http/https allowed): {trimmed}");
        }
        let without_scheme = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .unwrap_or("");
        let host_port = without_scheme.split('/').next().unwrap_or("");
        let host = host_port.split(':').next().unwrap_or("");

        if host == "169.254.169.254" || host == "metadata.google.internal" {
            bail!("Blocked cloud metadata endpoint: {host}");
        }
        if !self.allow_loopback && (host == "localhost" || host == "127.0.0.1" || host == "::1") {
            bail!("Blocked loopback address during autonomous surfing: {host}");
        }
        for blocked in &self.config.blocked_domains {
            let b = blocked.to_lowercase();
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
        ])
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
            if t.get("type").and_then(|v| v.as_str()) == Some("page") {
                if let Some(ws) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) {
                    return Ok(ws.to_string());
                }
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
            if t.get("type").and_then(|v| v.as_str()) == Some("page") {
                if let Some(ws) = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) {
                    return Ok(ws.to_string());
                }
            }
        }
        bail!("unable to obtain CDP page WebSocket target")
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

        // Poll document.readyState up to 8s so client-side JS frameworks finish hydrating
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
            .context("CDP Runtime.evaluate returned no string value")?;

        #[derive(Deserialize)]
        struct RawExtract {
            title: String,
            url: String,
            text_excerpt: String,
            links: Vec<PageLink>,
        }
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
        #[derive(Deserialize)]
        struct RawExtract {
            title: String,
            url: String,
            text_excerpt: String,
            links: Vec<PageLink>,
        }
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
                l.text.len() >= 12
                    && l.href != first.url
                    && self.validate_url(&l.href).is_ok()
            })
            .cloned();
        visited.push(first);

        if let Some(hop) = candidate_hop {
            if let Ok(second) = self.navigate_and_extract(&hop.href).await {
                visited.push(second);
            }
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
        let resp = self.http.get(url).send().await.context("HTTP GET fallback")?;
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
            "headless_surf" | _ => {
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
        + futures_util::Stream<Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Unpin,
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
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if val.get("id").and_then(|v| v.as_u64()) == Some(id) {
                        if let Some(err) = val.get("error") {
                            bail!("CDP `{method}` error: {err}");
                        }
                        return Ok(val);
                    }
                }
            }
            Some(Ok(Message::Close(_))) | None => bail!("CDP websocket closed during `{method}`"),
            _ => continue,
        }
    }
}

/// Lightweight HTML parser fallback when headless Chrome is unavailable.
pub fn parse_html_digest(url: &str, html: &str) -> PageDigest {
    let lower = html.to_lowercase();
    let title = if let (Some(s), Some(e)) = (lower.find("<title>"), lower.find("</title>")) {
        if s + 7 < e {
            html[s + 7..e].trim().to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    // Strip script/style blocks and tags cleanly
    let mut text = String::with_capacity(html.len().min(4096));
    let mut in_tag = false;
    let mut last_space = true;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !last_space {
                    text.push(' ');
                    last_space = true;
                }
            }
            c if !in_tag => {
                if c.is_whitespace() {
                    if !last_space {
                        text.push(' ');
                        last_space = true;
                    }
                } else {
                    text.push(c);
                    last_space = false;
                }
            }
            _ => {}
        }
        if text.len() >= 3500 {
            break;
        }
    }

    // Extract simple href links
    let mut links = Vec::new();
    let mut rest = html;
    while let Some(idx) = rest.find("href=\"http") {
        let after = &rest[idx + 6..];
        if let Some(end_q) = after.find('"') {
            let href = after[..end_q].to_string();
            let link_text = after[end_q + 1..]
                .split_once('>')
                .and_then(|(_, t)| t.split_once('<'))
                .map(|(inner, _)| inner.trim().to_string())
                .unwrap_or_else(|| href.clone());
            if !link_text.is_empty() && links.len() < 20 {
                links.push(PageLink {
                    text: link_text.chars().take(120).collect(),
                    href,
                });
            }
            rest = &after[end_q + 1..];
        } else {
            break;
        }
    }

    PageDigest {
        url: url.to_string(),
        title,
        text_excerpt: text.trim().to_string(),
        links,
        backend: "http_html_fallback".to_string(),
    }
}
