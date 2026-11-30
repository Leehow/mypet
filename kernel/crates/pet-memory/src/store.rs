use crate::embedder::{cosine_similarity, decode_vector_blob, embed_text, encode_vector_blob};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SemanticFact {
    pub id: String,
    pub category: String,
    pub subject: String,
    pub content: String,
    pub confidence: f64,
    pub source_episode_id: Option<String>,
    pub updated_at: i64,
    pub rrf_score: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EpisodicMemory {
    pub id: String,
    pub started_at: i64,
    pub summary: String,
    pub raw_trace: String,
    pub emotional_valence: f64,
    pub consolidated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvolvableToolRecord {
    pub tool_id: String,
    pub name: String,
    pub description: String,
    pub input_json_schema: String,
    pub active_tier: String,
    pub active_artifact_path: String,
    pub fallback_script_path: Option<String>,
    pub wasi_capabilities_json: Option<String>,
    pub stamina_cost: f64,
    pub call_count: i64,
    pub success_count: i64,
    pub avg_latency_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GoldenTraceRecord {
    pub id: i64,
    pub tool_id: String,
    pub input_args_json: String,
    pub expected_stdout: String,
    pub output_files_hash: Option<String>,
    pub baseline_duration_ms: i64,
    pub recorded_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvolutionCaseRecord {
    pub case_id: String,
    pub target_crate: String,
    pub pain_kind: String,
    pub surgeon_agent: String,
    pub git_commit_before: String,
    pub git_commit_after: Option<String>,
    pub status: String,
    pub trial_report_json: Option<String>,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryMissDiagnosis {
    NotIngested,
    RecallRankingMiss { matching_fact_ids: Vec<String> },
    PresentInTopK,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NremConsolidationReport {
    pub processed_episodes: usize,
    pub promoted_facts: usize,
    pub folded_summaries: usize,
}

/// Thread-safe handle to Cyber-Pet's single-file WAL SQLite 4D memory database.
#[derive(Clone)]
pub struct MemoryStore {
    conn: Arc<Mutex<Connection>>,
}

impl MemoryStore {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("open memory db {}", db_path.display()))?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;

            -- 1. Long-term Semantic & Host Persona Facts + FTS5 + Dense Vectors
            CREATE TABLE IF NOT EXISTS semantic_facts (
                id TEXT PRIMARY KEY,
                category TEXT NOT NULL,
                subject TEXT NOT NULL,
                content TEXT NOT NULL,
                confidence REAL DEFAULT 1.0,
                source_episode_id TEXT,
                updated_at INTEGER NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS semantic_facts_fts USING fts5(
                subject,
                content,
                content='semantic_facts',
                content_rowid='rowid',
                tokenize='unicode61'
            );

            CREATE TRIGGER IF NOT EXISTS semantic_facts_ai AFTER INSERT ON semantic_facts BEGIN
                INSERT INTO semantic_facts_fts(rowid, subject, content)
                VALUES (new.rowid, new.subject, new.content);
            END;

            CREATE TRIGGER IF NOT EXISTS semantic_facts_ad AFTER DELETE ON semantic_facts BEGIN
                INSERT INTO semantic_facts_fts(semantic_facts_fts, rowid, subject, content)
                VALUES ('delete', old.rowid, old.subject, old.content);
            END;

            CREATE TRIGGER IF NOT EXISTS semantic_facts_au AFTER UPDATE ON semantic_facts BEGIN
                INSERT INTO semantic_facts_fts(semantic_facts_fts, rowid, subject, content)
                VALUES ('delete', old.rowid, old.subject, old.content);
                INSERT INTO semantic_facts_fts(rowid, subject, content)
                VALUES (new.rowid, new.subject, new.content);
            END;

            CREATE TABLE IF NOT EXISTS semantic_fact_vectors (
                fact_id TEXT PRIMARY KEY REFERENCES semantic_facts(id) ON DELETE CASCADE,
                vector_blob BLOB NOT NULL
            );

            -- 2. Emotion-weighted Episodic Memories (Zstd-compressed traces)
            CREATE TABLE IF NOT EXISTS episodic_memories (
                id TEXT PRIMARY KEY,
                started_at INTEGER NOT NULL,
                summary TEXT NOT NULL,
                raw_trace_compressed BLOB,
                emotional_valence REAL NOT NULL,
                consolidated INTEGER DEFAULT 0
            );

            -- 3. Self-evolving Procedural Tool Registry
            CREATE TABLE IF NOT EXISTS evolvable_tools (
                tool_id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                description TEXT NOT NULL,
                input_json_schema TEXT NOT NULL,
                active_tier TEXT NOT NULL,
                active_artifact_path TEXT NOT NULL,
                fallback_script_path TEXT,
                wasi_capabilities_json TEXT,
                stamina_cost REAL NOT NULL,
                call_count INTEGER DEFAULT 0,
                success_count INTEGER DEFAULT 0,
                avg_latency_ms INTEGER DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS evolvable_tool_vectors (
                tool_id TEXT PRIMARY KEY REFERENCES evolvable_tools(tool_id) ON DELETE CASCADE,
                vector_blob BLOB NOT NULL
            );

            -- 4. Daytime Golden Traces for Nightly REM Rust/Wasm Equivalence Replay
            CREATE TABLE IF NOT EXISTS golden_traces (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                tool_id TEXT NOT NULL REFERENCES evolvable_tools(tool_id) ON DELETE CASCADE,
                input_args_json TEXT NOT NULL,
                expected_stdout TEXT NOT NULL,
                output_files_hash TEXT,
                baseline_duration_ms INTEGER NOT NULL,
                recorded_at INTEGER NOT NULL
            );

            -- 5. Self-Evolution Clinical Cases & Lineage
            CREATE TABLE IF NOT EXISTS evolution_cases (
                case_id TEXT PRIMARY KEY,
                target_crate TEXT NOT NULL,
                pain_kind TEXT NOT NULL,
                surgeon_agent TEXT NOT NULL,
                git_commit_before TEXT NOT NULL,
                git_commit_after TEXT,
                status TEXT NOT NULL,
                trial_report_json TEXT,
                created_at INTEGER NOT NULL
            );
            "#,
        )
        .context("initialize SQLite memory schema")?;
        Ok(())
    }

    // ---- Dimension 2: Semantic Persona (FTS5 + Dense Vector + RRF) ----

    pub fn upsert_semantic_fact(
        &self,
        category: &str,
        subject: &str,
        content: &str,
        confidence: f64,
        source_episode_id: Option<&str>,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let id = Uuid::new_v4().to_string();
        let vec_blob = encode_vector_blob(&embed_text(&format!("{subject} {content}")));

        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO semantic_facts (id, category, subject, content, confidence, source_episode_id, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            "#,
            params![id, category, subject, content, confidence, source_episode_id, now],
        )?;
        conn.execute(
            r#"
            INSERT OR REPLACE INTO semantic_fact_vectors (fact_id, vector_blob)
            VALUES (?1, ?2)
            "#,
            params![id, vec_blob],
        )?;
        Ok(id)
    }

    pub fn count_semantic_facts_in_categories(&self, categories: &[&str]) -> Result<usize> {
        if categories.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().unwrap();
        let placeholders = vec!["?"; categories.len()].join(", ");
        let sql = format!(
            "SELECT COUNT(*) FROM semantic_facts WHERE category IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let count: i64 = stmt.query_row(
            rusqlite::params_from_iter(categories.iter()),
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    /// Hybrid FTS5 (BM25) + Dense Cosine Vector search fused via Reciprocal Rank Fusion (RRF).
    pub fn search_semantic_facts(&self, query: &str, top_k: usize) -> Result<Vec<SemanticFact>> {
        let conn = self.conn.lock().unwrap();
        let k_const = 60.0_f64;
        let mut rrf_scores: HashMap<String, f64> = HashMap::new();

        // 1. FTS5 BM25 leg
        let fts_q = sanitize_fts_query(query);
        if !fts_q.is_empty() {
            let mut stmt = conn.prepare(
                r#"
                SELECT f.id
                FROM semantic_facts_fts fts
                JOIN semantic_facts f ON f.rowid = fts.rowid
                WHERE semantic_facts_fts MATCH ?1
                ORDER BY bm25(semantic_facts_fts) ASC
                LIMIT 30
                "#,
            )?;
            if let Ok(rows) = stmt.query_map(params![fts_q], |row| row.get::<_, String>(0)) {
                for (rank, id_res) in rows.enumerate() {
                    if let Ok(id) = id_res {
                        *rrf_scores.entry(id).or_insert(0.0) += 1.0 / (k_const + (rank + 1) as f64);
                    }
                }
            }
        }

        // 2. Exact short-term substring boost (critical for CJK & short config flags!)
        let q_lower = query.trim().to_lowercase();
        if !q_lower.is_empty() {
            let like_pattern = format!("%{}%", q_lower);
            let mut stmt = conn.prepare(
                r#"
                SELECT id FROM semantic_facts
                WHERE lower(subject) LIKE ?1 OR lower(content) LIKE ?1
                ORDER BY updated_at DESC
                LIMIT 20
                "#,
            )?;
            if let Ok(rows) = stmt.query_map(params![like_pattern], |row| row.get::<_, String>(0)) {
                for (rank, id_res) in rows.enumerate() {
                    if let Ok(id) = id_res {
                        *rrf_scores.entry(id).or_insert(0.0) +=
                            1.15 / (k_const + (rank + 1) as f64);
                    }
                }
            }
        }

        // 3. Dense vector cosine similarity leg
        let query_vec = embed_text(query);
        let mut vec_candidates: Vec<(String, f32)> = Vec::new();
        {
            let mut stmt = conn.prepare("SELECT fact_id, vector_blob FROM semantic_fact_vectors")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?;
            for r in rows.flatten() {
                let v = decode_vector_blob(&r.1);
                let sim = cosine_similarity(&query_vec, &v);
                if sim > 0.05 {
                    vec_candidates.push((r.0, sim));
                }
            }
        }
        vec_candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for (rank, (id, _)) in vec_candidates.into_iter().take(30).enumerate() {
            *rrf_scores.entry(id).or_insert(0.0) += 1.0 / (k_const + (rank + 1) as f64);
        }

        // 4. Hydrate top_k results sorted by RRF score
        let mut ranked: Vec<(String, f64)> = rrf_scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        ranked.truncate(top_k);

        let mut results = Vec::with_capacity(ranked.len());
        let mut get_stmt = conn.prepare(
            r#"
            SELECT id, category, subject, content, confidence, source_episode_id, updated_at
            FROM semantic_facts WHERE id = ?1
            "#,
        )?;
        for (id, score) in ranked {
            if let Ok(mut fact) = get_stmt.query_row(params![id], |row| {
                Ok(SemanticFact {
                    id: row.get(0)?,
                    category: row.get(1)?,
                    subject: row.get(2)?,
                    content: row.get(3)?,
                    confidence: row.get(4)?,
                    source_episode_id: row.get(5)?,
                    updated_at: row.get(6)?,
                    rrf_score: 0.0,
                })
            }) {
                fact.rrf_score = score;
                results.push(fact);
            }
        }

        Ok(results)
    }

    /// Metacognitive Nociceptor diagnostic scan: distinguishes missing ingestion from recall ranking miss.
    pub fn diagnose_memory_miss(&self, topic_keyword: &str) -> Result<MemoryMissDiagnosis> {
        let top5 = self.search_semantic_facts(topic_keyword, 5)?;
        let kw = topic_keyword.trim().to_lowercase();
        if top5.iter().any(|f| {
            f.subject.to_lowercase().contains(&kw) || f.content.to_lowercase().contains(&kw)
        }) {
            return Ok(MemoryMissDiagnosis::PresentInTopK);
        }

        // Full table scan fallback
        let conn = self.conn.lock().unwrap();
        let like = format!("%{kw}%");
        let mut stmt = conn.prepare(
            "SELECT id FROM semantic_facts WHERE lower(subject) LIKE ?1 OR lower(content) LIKE ?1",
        )?;
        let matches: Vec<String> = stmt
            .query_map(params![like], |row| row.get::<_, String>(0))?
            .flatten()
            .collect();

        if matches.is_empty() {
            Ok(MemoryMissDiagnosis::NotIngested)
        } else {
            Ok(MemoryMissDiagnosis::RecallRankingMiss {
                matching_fact_ids: matches,
            })
        }
    }

    // ---- Dimension 3: Emotion-Weighted Episodic Log + NREM Consolidation ----

    pub fn record_episode(
        &self,
        summary: &str,
        raw_trace: &str,
        emotional_valence: f64,
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();
        let compressed = zstd::encode_all(raw_trace.as_bytes(), 3)
            .context("zstd compress episodic raw_trace")?;

        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO episodic_memories (id, started_at, summary, raw_trace_compressed, emotional_valence, consolidated)
            VALUES (?1, ?2, ?3, ?4, ?5, 0)
            "#,
            params![id, now, summary, compressed, emotional_valence.clamp(0.0, 1.0)],
        )?;
        Ok(id)
    }

    pub fn recent_episodes(&self, limit: usize) -> Result<Vec<EpisodicMemory>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, started_at, summary, raw_trace_compressed, emotional_valence, consolidated
            FROM episodic_memories
            ORDER BY started_at DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            let blob: Option<Vec<u8>> = row.get(3)?;
            let raw_trace = blob
                .and_then(|b| zstd::decode_all(b.as_slice()).ok())
                .and_then(|v| String::from_utf8(v).ok())
                .unwrap_or_default();
            Ok(EpisodicMemory {
                id: row.get(0)?,
                started_at: row.get(1)?,
                summary: row.get(2)?,
                raw_trace,
                emotional_valence: row.get(4)?,
                consolidated: row.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    /// NREM Shallow-Sleep Consolidation:
    /// - High emotional valence (>= 0.65) -> promoted into permanent `semantic_facts`
    /// - Low valence (< 0.35) -> folded/compressed and marked archived (gradual natural forgetting)
    pub fn consolidate_nrem(&self) -> Result<NremConsolidationReport> {
        let pending: Vec<(String, String, f64)> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT id, summary, emotional_valence FROM episodic_memories WHERE consolidated = 0",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.flatten().collect()
        };

        let mut promoted = 0;
        let mut folded = 0;
        for (ep_id, summary, valence) in &pending {
            if *valence >= 0.65 {
                let subject = summary.chars().take(40).collect::<String>();
                let _ = self.upsert_semantic_fact(
                    "episodic_distilled",
                    &subject,
                    summary,
                    (*valence).clamp(0.5, 1.0),
                    Some(ep_id),
                );
                promoted += 1;
            } else {
                folded += 1;
            }
            let conn = self.conn.lock().unwrap();
            if *valence < 0.35 {
                // Fold low-salience raw trace to save space while preserving short summary
                let folded_summary = format!("[folded] {}", summary.chars().take(120).collect::<String>());
                conn.execute(
                    "UPDATE episodic_memories SET consolidated = 1, summary = ?1, raw_trace_compressed = NULL WHERE id = ?2",
                    params![folded_summary, ep_id],
                )?;
            } else {
                conn.execute(
                    "UPDATE episodic_memories SET consolidated = 1 WHERE id = ?1",
                    params![ep_id],
                )?;
            }
        }

        Ok(NremConsolidationReport {
            processed_episodes: pending.len(),
            promoted_facts: promoted,
            folded_summaries: folded,
        })
    }

    // ---- Dimension 4: Procedural Tool Registry & Golden Traces ----

    pub fn upsert_tool(&self, tool: &EvolvableToolRecord) -> Result<()> {
        let vec_blob =
            encode_vector_blob(&embed_text(&format!("{} {}", tool.name, tool.description)));
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO evolvable_tools (
                tool_id, name, description, input_json_schema, active_tier,
                active_artifact_path, fallback_script_path, wasi_capabilities_json,
                stamina_cost, call_count, success_count, avg_latency_ms
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(name) DO UPDATE SET
                description = excluded.description,
                input_json_schema = excluded.input_json_schema,
                active_tier = excluded.active_tier,
                active_artifact_path = excluded.active_artifact_path,
                fallback_script_path = COALESCE(excluded.fallback_script_path, evolvable_tools.fallback_script_path),
                wasi_capabilities_json = COALESCE(excluded.wasi_capabilities_json, evolvable_tools.wasi_capabilities_json),
                stamina_cost = excluded.stamina_cost
            "#,
            params![
                tool.tool_id,
                tool.name,
                tool.description,
                tool.input_json_schema,
                tool.active_tier,
                tool.active_artifact_path,
                tool.fallback_script_path,
                tool.wasi_capabilities_json,
                tool.stamina_cost,
                tool.call_count,
                tool.success_count,
                tool.avg_latency_ms,
            ],
        )?;
        // Fetch actual tool_id in case conflict kept the existing primary key
        let actual_id: String = conn.query_row(
            "SELECT tool_id FROM evolvable_tools WHERE name = ?1",
            params![tool.name],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO evolvable_tool_vectors (tool_id, vector_blob) VALUES (?1, ?2)",
            params![actual_id, vec_blob],
        )?;
        Ok(())
    }

    pub fn get_tool_by_name(&self, name: &str) -> Result<Option<EvolvableToolRecord>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            r#"
            SELECT tool_id, name, description, input_json_schema, active_tier,
                   active_artifact_path, fallback_script_path, wasi_capabilities_json,
                   stamina_cost, call_count, success_count, avg_latency_ms
            FROM evolvable_tools WHERE name = ?1
            "#,
            params![name],
            row_to_tool,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_tools(&self) -> Result<Vec<EvolvableToolRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT tool_id, name, description, input_json_schema, active_tier,
                   active_artifact_path, fallback_script_path, wasi_capabilities_json,
                   stamina_cost, call_count, success_count, avg_latency_ms
            FROM evolvable_tools
            ORDER BY stamina_cost ASC, call_count DESC
            "#,
        )?;
        let rows = stmt.query_map([], row_to_tool)?;
        Ok(rows.flatten().collect())
    }

    pub fn search_tools(&self, query: &str, top_k: usize) -> Result<Vec<EvolvableToolRecord>> {
        let q_vec = embed_text(query);
        let q_lower = query.to_lowercase();
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT t.tool_id, t.name, t.description, t.input_json_schema, t.active_tier,
                   t.active_artifact_path, t.fallback_script_path, t.wasi_capabilities_json,
                   t.stamina_cost, t.call_count, t.success_count, t.avg_latency_ms, v.vector_blob
            FROM evolvable_tools t
            LEFT JOIN evolvable_tool_vectors v ON v.tool_id = t.tool_id
            "#,
        )?;
        let mut scored: Vec<(f32, EvolvableToolRecord)> = stmt
            .query_map([], |row| {
                let rec = row_to_tool(row)?;
                let blob: Option<Vec<u8>> = row.get(12)?;
                Ok((rec, blob))
            })?
            .flatten()
            .map(|(rec, blob)| {
                let mut score = blob
                    .map(|b| cosine_similarity(&q_vec, &decode_vector_blob(&b)))
                    .unwrap_or(0.0);
                if rec.name.to_lowercase().contains(&q_lower)
                    || q_lower.contains(&rec.name.to_lowercase())
                {
                    score += 0.6;
                }
                (score, rec)
            })
            .collect();

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored.into_iter().take(top_k).map(|(_, r)| r).collect())
    }

    pub fn record_tool_call(&self, tool_name: &str, success: bool, duration_ms: u64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            UPDATE evolvable_tools
            SET call_count = call_count + 1,
                success_count = success_count + ?2,
                avg_latency_ms = CASE
                    WHEN call_count = 0 THEN ?3
                    ELSE (avg_latency_ms * call_count + ?3) / (call_count + 1)
                END
            WHERE name = ?1
            "#,
            params![tool_name, if success { 1_i64 } else { 0_i64 }, duration_ms as i64],
        )?;
        Ok(())
    }

    pub fn record_golden_trace(
        &self,
        tool_id: &str,
        input_args_json: &str,
        expected_stdout: &str,
        output_files_hash: Option<&str>,
        baseline_duration_ms: u64,
    ) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO golden_traces (
                tool_id, input_args_json, expected_stdout, output_files_hash,
                baseline_duration_ms, recorded_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            "#,
            params![
                tool_id,
                input_args_json,
                expected_stdout,
                output_files_hash,
                baseline_duration_ms as i64,
                now
            ],
        )?;
        Ok(())
    }

    pub fn list_golden_traces(&self, tool_id: &str) -> Result<Vec<GoldenTraceRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, tool_id, input_args_json, expected_stdout, output_files_hash,
                   baseline_duration_ms, recorded_at
            FROM golden_traces
            WHERE tool_id = ?1
            ORDER BY id ASC
            "#,
        )?;
        let rows = stmt.query_map(params![tool_id], |row| {
            Ok(GoldenTraceRecord {
                id: row.get(0)?,
                tool_id: row.get(1)?,
                input_args_json: row.get(2)?,
                expected_stdout: row.get(3)?,
                output_files_hash: row.get(4)?,
                baseline_duration_ms: row.get(5)?,
                recorded_at: row.get(6)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    /// Returns draft Python/Shell scripts called >= `min_calls` times for REM Rust/Wasm forging.
    pub fn dreamforge_candidates(&self, min_calls: i64) -> Result<Vec<EvolvableToolRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT tool_id, name, description, input_json_schema, active_tier,
                   active_artifact_path, fallback_script_path, wasi_capabilities_json,
                   stamina_cost, call_count, success_count, avg_latency_ms
            FROM evolvable_tools
            WHERE active_tier = 'draft_script' AND call_count >= ?1
            ORDER BY call_count DESC, avg_latency_ms DESC
            "#,
        )?;
        let rows = stmt.query_map(params![min_calls], row_to_tool)?;
        Ok(rows.flatten().collect())
    }

    /// Atomically swaps a draft script tool to its verified compiled Wasm/Rust tier while keeping Python fallback.
    pub fn promote_tool_artifact(
        &self,
        tool_id: &str,
        new_tier: &str,
        new_artifact_path: &str,
        new_stamina_cost: f64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            UPDATE evolvable_tools
            SET fallback_script_path = COALESCE(fallback_script_path, active_artifact_path),
                active_tier = ?2,
                active_artifact_path = ?3,
                stamina_cost = ?4
            WHERE tool_id = ?1
            "#,
            params![tool_id, new_tier, new_artifact_path, new_stamina_cost],
        )?;
        Ok(())
    }

    /// Computes recent tool error rate for chronic nightly review.
    pub fn chronic_tool_error_rate(&self) -> Result<(i64, i64)> {
        let conn = self.conn.lock().unwrap();
        let (calls, successes): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(call_count), 0), COALESCE(SUM(success_count), 0) FROM evolvable_tools",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((calls, successes))
    }

    // ---- Evolution Cases Lineage ----

    pub fn upsert_evolution_case(&self, rec: &EvolutionCaseRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO evolution_cases (
                case_id, target_crate, pain_kind, surgeon_agent,
                git_commit_before, git_commit_after, status, trial_report_json, created_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(case_id) DO UPDATE SET
                git_commit_after = excluded.git_commit_after,
                status = excluded.status,
                trial_report_json = excluded.trial_report_json
            "#,
            params![
                rec.case_id,
                rec.target_crate,
                rec.pain_kind,
                rec.surgeon_agent,
                rec.git_commit_before,
                rec.git_commit_after,
                rec.status,
                rec.trial_report_json,
                rec.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_evolution_cases(&self, limit: usize) -> Result<Vec<EvolutionCaseRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT case_id, target_crate, pain_kind, surgeon_agent,
                   git_commit_before, git_commit_after, status, trial_report_json, created_at
            FROM evolution_cases
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(EvolutionCaseRecord {
                case_id: row.get(0)?,
                target_crate: row.get(1)?,
                pain_kind: row.get(2)?,
                surgeon_agent: row.get(3)?,
                git_commit_before: row.get(4)?,
                git_commit_after: row.get(5)?,
                status: row.get(6)?,
                trial_report_json: row.get(7)?,
                created_at: row.get(8)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }
}

fn row_to_tool(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvolvableToolRecord> {
    Ok(EvolvableToolRecord {
        tool_id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        input_json_schema: row.get(3)?,
        active_tier: row.get(4)?,
        active_artifact_path: row.get(5)?,
        fallback_script_path: row.get(6)?,
        wasi_capabilities_json: row.get(7)?,
        stamina_cost: row.get(8)?,
        call_count: row.get(9)?,
        success_count: row.get(10)?,
        avg_latency_ms: row.get(11)?,
    })
}

fn sanitize_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect();
    tokens.join(" OR ")
}
