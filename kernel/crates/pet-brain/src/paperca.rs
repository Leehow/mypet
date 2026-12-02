//! The host's paper library, Paperca (a separate app on this Mac), as the pet's research memory.
//!
//! - **Chat**: when what the host says (or is doing on screen) relates to papers in the library, she asks
//!   the running Paperca app for the most relevant papers and reads the relevant page, then answers with
//!   the original text and its source at hand. This goes through Paperca's local app channel
//!   (`<data dir>/app.sock`, one JSON line `{"tool":{"name","args"}}` per request): the same library
//!   tools Paperca's own `paperca mcp` server relays to (`semantic_search`, `read_pages`, `get_paper`).
//! - **Knowledge graph**: Paperca's paper cards (question, approach, findings, concepts) and its
//!   citation/similarity edges are imported periodically, read-only from its database (no tool exposes
//!   the cards), replacing the pet's own first-page skims and filename-token "concepts".
//!
//! Tunables live in `<PET_HOME>/live/paperca.toml`.

use crate::live_config::LiveTomlFile;
use anyhow::{Context, Result};
use pet_memory::{MemoryStore, RecallSource, RecalledMemory};
use pet_spine::PetPaths;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../assets/paperca.toml");
pub const CONFIG_FILE_NAME: &str = "paperca.toml";
/// KG entity type for papers imported from Paperca; their summary ends with `PAPER_ID_TAG<id>）`.
pub const PAPER_ENTITY_TYPE: &str = "paper";
const PAPER_ID_TAG: &str = "Paperca #";
const IMPORT_STATE_KEY: &str = "paperca_import_mtime";

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ChatConfig {
    pub enabled: bool,
    pub gate_min_score: f64,
    pub semantic_limit: usize,
    pub papers_to_read: usize,
    pub page_chars: usize,
    pub timeout_secs: u64,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self { enabled: true, gate_min_score: 0.45, semantic_limit: 4, papers_to_read: 2, page_chars: 1600, timeout_secs: 6 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ImportConfig {
    pub enabled: bool,
    pub interval_hours: f64,
    pub retire_legacy_concepts: bool,
}

impl Default for ImportConfig {
    fn default() -> Self {
        Self { enabled: true, interval_hours: 6.0, retire_legacy_concepts: true }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PapercaConfig {
    pub enabled: bool,
    pub data_dir: String,
    pub chat: ChatConfig,
    pub import: ImportConfig,
}

impl PapercaConfig {
    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).context("invalid paperca.toml")
    }

    pub fn data_dir(&self) -> PathBuf {
        if !self.data_dir.trim().is_empty() {
            return PathBuf::from(self.data_dir.trim());
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home).join("Library/Application Support/paperca")
    }
}

static ACTIVE: Mutex<Option<LiveTomlFile<PapercaConfig>>> = Mutex::new(None);

fn config_file(path: PathBuf) -> LiveTomlFile<PapercaConfig> {
    LiveTomlFile::new(path, DEFAULT_CONFIG_TOML, PapercaConfig::parse)
}

pub fn init(paths: &PetPaths) -> PathBuf {
    let path = paths.live_dir().join(CONFIG_FILE_NAME);
    let mut file = config_file(path.clone());
    file.refresh();
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    path
}

#[cfg(not(test))]
pub fn current() -> Arc<PapercaConfig> {
    let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(|| config_file(PetPaths::from_env_or_default().live_dir().join(CONFIG_FILE_NAME)))
        .refresh()
}

#[cfg(test)]
pub fn current() -> Arc<PapercaConfig> {
    Arc::new(PapercaConfig::parse(DEFAULT_CONFIG_TOML).unwrap())
}

// ---- The running app's local channel ----

/// Runs one Paperca library tool through the app channel. `None` when the app is not running,
/// times out, or the tool failed.
pub async fn call_tool(data_dir: &std::path::Path, name: &str, args: Value, timeout: Duration) -> Option<String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let sock = data_dir.join("app.sock");
    let fut = async {
        let mut stream = tokio::net::UnixStream::connect(&sock).await.ok()?;
        let line = format!("{}\n", json!({ "tool": { "name": name, "args": args } }));
        stream.write_all(line.as_bytes()).await.ok()?;
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).await.ok()?;
        let v: Value = serde_json::from_str(reply.trim()).ok()?;
        if v["ok"].as_bool() == Some(false) {
            return None;
        }
        v["content"].as_str().map(str::to_string)
    };
    tokio::time::timeout(timeout, fut).await.ok().flatten()
}

/// `(paper id, most relevant page)` from a `semantic_search` / `search_library` listing, whose lines
/// start with `[paper:ID]` and may carry `最相关：第 N 页`.
pub fn parse_paper_hits(listing: &str) -> Vec<(i64, Option<u32>)> {
    let mut out = Vec::new();
    for line in listing.lines() {
        let Some(rest) = line.trim_start().strip_prefix("[paper:") else { continue };
        let Some(end) = rest.find(']') else { continue };
        let Ok(id) = rest[..end].trim().parse::<i64>() else { continue };
        let page = line
            .find("最相关：第")
            .and_then(|i| line[i + "最相关：第".len()..].trim_start().split_whitespace().next().map(str::to_string))
            .and_then(|n| n.trim_end_matches('页').parse::<u32>().ok());
        if !out.iter().any(|(x, _): &(i64, Option<u32>)| *x == id) {
            out.push((id, page));
        }
    }
    out
}

/// The Paperca id of an imported paper entity.
pub fn paper_id_of(summary: &str) -> Option<i64> {
    let i = summary.rfind(PAPER_ID_TAG)?;
    summary[i + PAPER_ID_TAG.len()..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

fn clip(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= n {
        flat
    } else {
        format!("{}…", flat.chars().take(n.saturating_sub(1)).collect::<String>())
    }
}

/// Paper ids among recalled memories that clear the gate, best first.
pub fn gated_paper_ids(recalled: &[RecalledMemory], gate: f64) -> Vec<i64> {
    recalled
        .iter()
        .filter(|m| m.score >= gate)
        .filter(|m| matches!(&m.source, RecallSource::KgEntity { entity_type, .. } if entity_type == PAPER_ENTITY_TYPE))
        .filter_map(|m| paper_id_of(&m.text))
        .collect()
}

/// For a chat turn already judged research-related (`seed_ids` non-empty): asks Paperca for the
/// closest papers to `query`, reads the most relevant page (or the abstract) of the top ones, and
/// returns a system-prompt block. Empty when Paperca is not reachable.
pub async fn chat_paper_block(cfg: &PapercaConfig, query: &str, seed_ids: &[i64]) -> String {
    let dir = cfg.data_dir();
    let timeout = Duration::from_secs(cfg.chat.timeout_secs.max(1));
    let mut hits: Vec<(i64, Option<u32>)> = Vec::new();
    if let Some(listing) =
        call_tool(&dir, "semantic_search", json!({ "query": query, "limit": cfg.chat.semantic_limit }), timeout).await
    {
        hits = parse_paper_hits(&listing);
    }
    // Papers her own memory linked to the topic come first; semantic hits fill in (and give pages).
    let mut order: Vec<(i64, Option<u32>)> = Vec::new();
    for id in seed_ids {
        let page = hits.iter().find(|(h, _)| h == id).and_then(|(_, p)| *p);
        order.push((*id, page));
    }
    for h in hits {
        if !order.iter().any(|(id, _)| *id == h.0) {
            order.push(h);
        }
    }
    let mut parts = Vec::new();
    for (id, page) in order.into_iter().take(cfg.chat.papers_to_read.max(1)) {
        let Some(meta) = call_tool(&dir, "get_paper", json!({ "paper_id": id }), timeout).await else { continue };
        let title = meta.lines().next().unwrap_or("").trim().to_string();
        let body = match page {
            Some(p) => call_tool(&dir, "read_pages", json!({ "paper_id": id, "from": p }), timeout)
                .await
                .map(|t| format!("第 {p} 页原文：{}", clip(&t, cfg.chat.page_chars))),
            None => None,
        }
        .or_else(|| {
            meta.find("摘要：").map(|i| format!("摘要：{}", clip(&meta[i + "摘要：".len()..], cfg.chat.page_chars)))
        });
        let Some(body) = body else { continue };
        parts.push(format!("- {title}\n  {body}"));
    }
    if parts.is_empty() {
        return String::new();
    }
    format!(
        "\n【刚从主人的 Paperca 论文库里翻到的原文（和眼下话题最相关的几篇；[paper:ID] 是论文编号）】\n{}\n\
         用法：像懂行的同门那样，用这些原文里的具体内容回答（方法、数据、结论），自然说出是哪篇、第几页（比如“Wiedemann 2024 那篇第 3 页讲…”）；原文没写的不要编；和主人问的不相关就别硬扯。",
        parts.join("\n")
    )
}

// ---- Importing cards and edges into the knowledge graph ----

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Card {
    question: String,
    approach: String,
    findings: Vec<String>,
    materials: String,
    concepts: Vec<CardConcept>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CardConcept {
    kind: String,
    name: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    pub papers: usize,
    pub concepts: usize,
    pub links: usize,
    pub retired: usize,
}

fn entity_name(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect()
}

/// Imports Paperca's cards, concepts and paper-to-paper edges into the pet's KG (read-only on Paperca).
pub fn import_into_memory(paperca_db: &std::path::Path, memory: &MemoryStore, cfg: &ImportConfig) -> Result<ImportReport> {
    use rusqlite::{Connection, OpenFlags};
    let conn = Connection::open_with_flags(paperca_db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("open {}", paperca_db.display()))?;
    let mut report = ImportReport::default();

    // Latest card per work.
    let mut stmt = conn.prepare(
        r#"
        SELECT w.id, w.title, w.year, w.venue, c.card_json
        FROM works w
        JOIN paper_cards c ON c.work_id = w.id
        WHERE w.title IS NOT NULL AND w.title != ''
          AND c.at = (SELECT MAX(at) FROM paper_cards c2 WHERE c2.work_id = w.id)
        "#,
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut titles: HashMap<i64, String> = HashMap::new();
    let mut concept_counts: HashMap<String, (String, usize)> = HashMap::new();
    let mut paper_concepts: Vec<(String, String)> = Vec::new();
    for (id, title, year, venue, card_json) in rows.flatten() {
        let Ok(card) = serde_json::from_str::<Card>(&card_json) else { continue };
        let name = entity_name(&title);
        let mut summary = Vec::new();
        if !card.question.trim().is_empty() {
            summary.push(format!("问题：{}", card.question.trim()));
        }
        if !card.approach.trim().is_empty() {
            summary.push(format!("方法：{}", card.approach.trim()));
        }
        if !card.findings.is_empty() {
            summary.push(format!("发现：{}", card.findings.join("；")));
        }
        if !card.materials.trim().is_empty() {
            summary.push(format!("材料：{}", card.materials.trim()));
        }
        let concepts: Vec<String> = card.concepts.iter().map(|c| c.name.trim().to_string()).filter(|c| !c.is_empty()).collect();
        if !concepts.is_empty() {
            summary.push(format!("概念：{}", concepts.join("、")));
        }
        let source = [year.map(|y| y.to_string()), venue.filter(|v| !v.trim().is_empty())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let body = format!("{}（{} · {PAPER_ID_TAG}{id}）", summary.join("；"), source.trim());
        memory.upsert_kg_entity(&name, PAPER_ENTITY_TYPE, "host", &body, 0.95)?;
        for c in &card.concepts {
            let cname: String = c.name.trim().chars().take(60).collect();
            if cname.is_empty() {
                continue;
            }
            let e = concept_counts.entry(cname.clone()).or_insert_with(|| (c.kind.trim().to_string(), 0));
            e.1 += 1;
            paper_concepts.push((name.clone(), cname));
        }
        titles.insert(id, name);
        report.papers += 1;
    }
    drop(stmt);

    for (cname, (kind, n)) in &concept_counts {
        let summary = if kind.is_empty() {
            format!("主人论文库里 {n} 篇论文涉及的概念")
        } else {
            format!("{kind}；主人论文库里 {n} 篇论文涉及的概念")
        };
        memory.upsert_kg_entity(cname, "concept", "host", &summary, 0.9)?;
        report.concepts += 1;
    }
    for (paper, cname) in &paper_concepts {
        memory.upsert_kg_edge(paper, "studies_concept", cname, "host", 0.85, "Paperca 论文卡片")?;
        report.links += 1;
    }

    let mut stmt = conn.prepare("SELECT src_work, dst_work, type FROM edges WHERE type IN ('cites', 'similar')")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    for (s, d, t) in rows.flatten() {
        if let (Some(a), Some(b)) = (titles.get(&s), titles.get(&d)) {
            let rel = if t == "cites" { "cites" } else { "similar_to" };
            memory.upsert_kg_edge(a, rel, b, "host", if t == "cites" { 0.8 } else { 0.7 }, "Paperca")?;
            report.links += 1;
        }
    }
    drop(stmt);

    // Her own first-page skims of the same PDFs: mark them studied (so she does not skim them again)
    // with the card text, and retire the old filename-titled node.
    let mut stmt = conn.prepare("SELECT f.path, b.work_id FROM files f JOIN blobs b ON b.sha256 = f.blob_sha WHERE b.work_id IS NOT NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for (path, work) in rows.flatten() {
        let Some(name) = titles.get(&work) else { continue };
        if let Ok(Some(old_title)) = memory.host_artifact_title(&path) {
            if old_title != *name && memory.retire_kg_entity(&old_title).unwrap_or(0) > 0 {
                report.retired += 1;
            }
            let _ = memory.update_host_artifact_analysis(&path, name, &format!("见知识图谱「{name}」（{PAPER_ID_TAG}{work}）"), 2);
        }
    }
    drop(stmt);

    if cfg.retire_legacy_concepts {
        report.retired += memory.retire_kg_entities_like("concept", "从主人的「%」中提取的核心概念")?;
    }
    Ok(report)
}

/// Imports at startup and then every `interval_hours`, whenever Paperca's database changed.
pub fn spawn_periodic_import(memory: MemoryStore) {
    tokio::spawn(async move {
        loop {
            let cfg = current();
            if cfg.enabled && cfg.import.enabled {
                let db = cfg.data_dir().join("paperca.db");
                let mtime = std::fs::metadata(&db)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs().to_string());
                let last = memory.get_self_state_json(IMPORT_STATE_KEY).ok().flatten().map(|(v, _)| v);
                if let Some(m) = mtime.filter(|m| Some(format!("\"{m}\"")) != last) {
                    let mem = memory.clone();
                    let imp = cfg.import.clone();
                    let res = tokio::task::spawn_blocking(move || import_into_memory(&db, &mem, &imp)).await;
                    match res {
                        Ok(Ok(r)) => {
                            tracing::info!(papers = r.papers, concepts = r.concepts, links = r.links, retired = r.retired, "imported Paperca library");
                            let _ = memory.set_self_state_json(IMPORT_STATE_KEY, &format!("\"{m}\""));
                        }
                        Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "Paperca import failed"),
                        Err(e) => tracing::warn!(error = %e, "Paperca import task failed"),
                    }
                }
            }
            let hours = current().import.interval_hours.max(0.1);
            tokio::time::sleep(Duration::from_secs_f64(hours * 3600.0)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let c = PapercaConfig::parse(DEFAULT_CONFIG_TOML).unwrap();
        assert!(c.enabled && c.chat.enabled && c.import.enabled);
        assert!(c.data_dir().ends_with("Library/Application Support/paperca"));
    }

    #[test]
    fn parses_semantic_listing() {
        let l = "按意思最接近的 3 篇：\n[paper:132] Locating cellular contents — Chao Lin 等 (2022) · bioRxiv  最相关：第 4 页\n[paper:39] Quantification — B (2023)\n[paper:132] dup\n";
        assert_eq!(parse_paper_hits(l), vec![(132, Some(4)), (39, None)]);
    }

    #[test]
    fn paper_id_from_summary() {
        assert_eq!(paper_id_of("问题：x；发现：y（2024 Nature Communications · Paperca #115）"), Some(115));
        assert_eq!(paper_id_of("no tag"), None);
    }

    #[test]
    fn imports_cards_edges_and_retires_legacy_nodes() {
        let dir = std::env::temp_dir().join(format!("paperca-import-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("paperca.db");
        {
            let c = rusqlite::Connection::open(&db).unwrap();
            c.execute_batch(
                r#"
                CREATE TABLE works (id INTEGER PRIMARY KEY, title TEXT, year INTEGER, venue TEXT);
                CREATE TABLE paper_cards (work_id INTEGER, model TEXT, prompt_version TEXT, card_json TEXT, at INTEGER);
                CREATE TABLE edges (src_work INTEGER, dst_work INTEGER, type TEXT);
                CREATE TABLE files (path TEXT, blob_sha TEXT);
                CREATE TABLE blobs (sha256 TEXT, work_id INTEGER);
                INSERT INTO works VALUES (1, 'DeepDeWedge: missing wedge reconstruction', 2024, 'Nat Commun'), (2, 'IsoNet', 2022, NULL);
                INSERT INTO paper_cards VALUES (1, 'm', 'v1', '{"question":"如何去噪并补全缺失楔","approach":"自监督网络","findings":["对比度更高"],"concepts":[{"kind":"method","name":"missing wedge"}]}', 1);
                INSERT INTO paper_cards VALUES (2, 'm', 'v1', '{"question":"各向同性重建","concepts":[{"kind":"method","name":"missing wedge"}]}', 1);
                INSERT INTO edges VALUES (1, 2, 'cites'), (1, 2, 'similar');
                INSERT INTO files VALUES ('/papers/wiedemann.pdf', 'abc');
                INSERT INTO blobs VALUES ('abc', 1);
                "#,
            )
            .unwrap();
        }
        let memory = MemoryStore::open_in_memory().unwrap();
        memory.upsert_kg_entity("fmolb", "concept", "host", "从主人的「Navarro2022」中提取的核心概念", 0.88).unwrap();
        memory
            .upsert_host_artifact(&pet_memory::HostArtifactRecord {
                path: "/papers/wiedemann.pdf".into(),
                kind: "paper_pdf".into(),
                title: "Wiedemann2024-A-deep-learning".into(),
                domain: "cryo".into(),
                mtime_unix: 1,
                size_bytes: 1,
                excerpt: String::new(),
                summary: String::new(),
                analyzed_stage: 1,
                updated_at: 1,
            })
            .unwrap();
        memory.upsert_kg_entity("Wiedemann2024-A-deep-learning", "paper_pdf", "host", "关键词：…", 0.9).unwrap();

        let r = import_into_memory(&db, &memory, &ImportConfig::default()).unwrap();
        assert_eq!(r.papers, 2);
        assert_eq!(r.concepts, 1);
        assert_eq!(r.retired, 2, "old filename node and legacy concept");
        let edges = memory.kg_edges_touching("DeepDeWedge: missing wedge reconstruction", 10).unwrap();
        assert!(edges.iter().any(|e| e.relation == "cites"));
        assert!(edges.iter().any(|e| e.relation == "studies_concept" && e.dst_name == "missing wedge"));
        assert!(memory.kg_edges_touching("fmolb", 5).unwrap().is_empty());
        let ents = memory.search_kg_entities("缺失楔 自监督", 5).unwrap();
        assert!(ents.iter().any(|e| e.entity_type == PAPER_ENTITY_TYPE && paper_id_of(&e.summary) == Some(1)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
