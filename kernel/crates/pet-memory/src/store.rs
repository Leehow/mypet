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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KgEntity {
    pub id: String,
    pub name: String,
    pub entity_type: String,
    pub source_ring: String,
    pub summary: String,
    pub confidence: f64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KgEdge {
    pub id: String,
    pub src_name: String,
    pub relation: String,
    pub dst_name: String,
    pub source_ring: String,
    pub weight: f64,
    pub evidence: String,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KnowledgeHole {
    pub entity_name: String,
    pub reason: String,
    pub source_ring: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostArtifactRecord {
    pub path: String,
    pub kind: String,
    pub title: String,
    pub domain: String,
    pub mtime_unix: i64,
    pub size_bytes: i64,
    pub excerpt: String,
    pub summary: String,
    /// 0 = cataloged, 1 = excerpt & KG indexed, 2 = deep REM dream synthesized
    pub analyzed_stage: i64,
    pub updated_at: i64,
}

/// Thread-safe handle to Cyber-Pet's single-file WAL SQLite 4D memory database.
#[derive(Clone)]
pub struct MemoryStore {
    pub(crate) conn: Arc<Mutex<Connection>>,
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

            -- 6. Lightweight Local Knowledge Graph (1-2 hop relational memory + epistemic hole detection)
            CREATE TABLE IF NOT EXISTS kg_entities (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                entity_type TEXT NOT NULL,
                source_ring TEXT NOT NULL,
                summary TEXT NOT NULL,
                confidence REAL DEFAULT 1.0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS kg_edges (
                id TEXT PRIMARY KEY,
                src_name TEXT NOT NULL,
                relation TEXT NOT NULL,
                dst_name TEXT NOT NULL,
                source_ring TEXT NOT NULL,
                weight REAL DEFAULT 1.0,
                evidence TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                UNIQUE(src_name, relation, dst_name)
            );

            CREATE INDEX IF NOT EXISTS idx_kg_edges_src ON kg_edges(src_name);
            CREATE INDEX IF NOT EXISTS idx_kg_edges_dst ON kg_edges(dst_name);

            -- 7. Deep Host Artifact Index (Papers, Biology Notes, Research & Code Projects) + FTS5
            CREATE TABLE IF NOT EXISTS host_artifacts (
                path TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                domain TEXT NOT NULL,
                mtime_unix INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL,
                excerpt TEXT NOT NULL DEFAULT '',
                summary TEXT NOT NULL DEFAULT '',
                analyzed_stage INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS host_artifacts_fts USING fts5(
                title,
                domain,
                excerpt,
                summary,
                content='host_artifacts',
                content_rowid='rowid',
                tokenize='unicode61'
            );

            CREATE TRIGGER IF NOT EXISTS host_artifacts_ai AFTER INSERT ON host_artifacts BEGIN
                INSERT INTO host_artifacts_fts(rowid, title, domain, excerpt, summary)
                VALUES (new.rowid, new.title, new.domain, new.excerpt, new.summary);
            END;

            CREATE TRIGGER IF NOT EXISTS host_artifacts_ad AFTER DELETE ON host_artifacts BEGIN
                INSERT INTO host_artifacts_fts(host_artifacts_fts, rowid, title, domain, excerpt, summary)
                VALUES ('delete', old.rowid, old.title, old.domain, old.excerpt, old.summary);
            END;

            CREATE TRIGGER IF NOT EXISTS host_artifacts_au AFTER UPDATE ON host_artifacts BEGIN
                INSERT INTO host_artifacts_fts(host_artifacts_fts, rowid, title, domain, excerpt, summary)
                VALUES ('delete', old.rowid, old.title, old.domain, old.excerpt, old.summary);
                INSERT INTO host_artifacts_fts(rowid, title, domain, excerpt, summary)
                VALUES (new.rowid, new.title, new.domain, new.excerpt, new.summary);
            END;
            "#,
        )
        .context("initialize SQLite memory schema")?;
        crate::life::init_digital_life_schema(&conn)?;
        Ok(())
    }

    // ---- Dimension 2: Semantic Persona (FTS5 + CJK Bigram + Dense Vector + RRF) ----

    pub fn upsert_semantic_fact(
        &self,
        category: &str,
        subject: &str,
        content: &str,
        confidence: f64,
        source_episode_id: Option<&str>,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let vec_blob = encode_vector_blob(&embed_text(&format!("{subject} {content}")));

        let conn = self.conn.lock().unwrap();
        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM semantic_facts WHERE category = ?1 AND subject = ?2 ORDER BY updated_at DESC LIMIT 1",
                params![category, subject],
                |r| r.get(0),
            )
            .optional()?;

        let id = if let Some(eid) = existing_id {
            conn.execute(
                r#"
                UPDATE semantic_facts
                SET content = ?1, confidence = ?2, source_episode_id = COALESCE(?3, source_episode_id), updated_at = ?4
                WHERE id = ?5
                "#,
                params![content, confidence, source_episode_id, now, eid],
            )?;
            eid
        } else {
            let new_id = Uuid::new_v4().to_string();
            conn.execute(
                r#"
                INSERT INTO semantic_facts (id, category, subject, content, confidence, source_episode_id, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                "#,
                params![new_id, category, subject, content, confidence, source_episode_id, now],
            )?;
            new_id
        };
        conn.execute(
            r#"
            INSERT OR REPLACE INTO semantic_fact_vectors (fact_id, vector_blob)
            VALUES (?1, ?2)
            "#,
            params![id, vec_blob],
        )?;
        Ok(id)
    }

    /// Always-available core persona & worldview facts (Self, Host, Projects, Habitat, Own Opinions/Interests).
    /// Prevents short Chinese queries from ever losing sight of who DaFeiYu or her host is.
    pub fn list_core_persona_facts(&self, limit: usize) -> Result<Vec<SemanticFact>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, category, subject, content, confidence, source_episode_id, updated_at
            FROM semantic_facts
            WHERE category IN (
                'self_identity', 'identity', 'research', 'dream_insight', 'host_habitat', 'project',
                'preference', 'own_opinion', 'personal_interest'
            )
            ORDER BY
                CASE category
                    WHEN 'identity' THEN 1
                    WHEN 'research' THEN 2
                    WHEN 'dream_insight' THEN 3
                    WHEN 'project' THEN 4
                    WHEN 'host_habitat' THEN 5
                    WHEN 'own_opinion' THEN 6
                    WHEN 'personal_interest' THEN 7
                    WHEN 'preference' THEN 8
                    WHEN 'self_identity' THEN 9
                    ELSE 10
                END ASC,
                updated_at DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![(limit * 2) as i64], |row| {
            Ok(SemanticFact {
                id: row.get(0)?,
                category: row.get(1)?,
                subject: row.get(2)?,
                content: row.get(3)?,
                confidence: row.get(4)?,
                source_episode_id: row.get(5)?,
                updated_at: row.get(6)?,
                rrf_score: 1.0,
            })
        })?;
        // Deduplicate by (category, subject), keeping newest
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for fact in rows.flatten() {
            let key = (fact.category.clone(), fact.subject.clone());
            if seen.insert(key) {
                out.push(fact);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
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

        // 2. Exact substring + CJK bigram & Chinese intent-anchor leg
        // Fixes short Chinese queries like "我是做什么的" where FTS5 unicode61 sees 1 unspaced token.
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
                            1.25 / (k_const + (rank + 1) as f64);
                    }
                }
            }

            // CJK bigrams + semantic intent anchors
            let terms = extract_query_terms(&q_lower);
            if !terms.is_empty() {
                let mut stmt = conn.prepare(
                    r#"
                    SELECT id, lower(category), lower(subject), lower(content)
                    FROM semantic_facts
                    "#,
                )?;
                let mut term_hits: Vec<(String, f64)> = Vec::new();
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                }) {
                    for r in rows.flatten() {
                        let mut score = 0.0_f64;
                        for (term, weight) in &terms {
                            if r.2.contains(term) {
                                score += 1.6 * weight;
                            } else if r.3.contains(term) {
                                score += 1.0 * weight;
                            } else if r.1.contains(term) {
                                score += 0.9 * weight;
                            }
                        }
                        if score > 0.0 {
                            term_hits.push((r.0, score));
                        }
                    }
                }
                term_hits.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                for (rank, (id, _)) in term_hits.into_iter().take(25).enumerate() {
                    *rrf_scores.entry(id).or_insert(0.0) += 1.15 / (k_const + (rank + 1) as f64);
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

    // ---- Dimension 5: Lightweight SQLite Knowledge Graph (1-2 Hop Subgraph + Knowledge Holes) ----

    pub fn upsert_kg_entity(
        &self,
        name: &str,
        entity_type: &str,
        source_ring: &str,
        summary: &str,
        confidence: f64,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let id = Uuid::new_v4().to_string();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO kg_entities (id, name, entity_type, source_ring, summary, confidence, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(name) DO UPDATE SET
                entity_type = excluded.entity_type,
                source_ring = excluded.source_ring,
                summary = excluded.summary,
                confidence = MAX(kg_entities.confidence, excluded.confidence),
                updated_at = excluded.updated_at
            "#,
            params![id, name.trim(), entity_type, source_ring, summary, confidence, now],
        )?;
        let actual_id: String = conn.query_row(
            "SELECT id FROM kg_entities WHERE name = ?1",
            params![name.trim()],
            |r| r.get(0),
        )?;
        Ok(actual_id)
    }

    pub fn upsert_kg_edge(
        &self,
        src_name: &str,
        relation: &str,
        dst_name: &str,
        source_ring: &str,
        weight: f64,
        evidence: &str,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let id = Uuid::new_v4().to_string();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO kg_edges (id, src_name, relation, dst_name, source_ring, weight, evidence, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(src_name, relation, dst_name) DO UPDATE SET
                source_ring = excluded.source_ring,
                weight = MAX(kg_edges.weight, excluded.weight),
                evidence = excluded.evidence,
                updated_at = excluded.updated_at
            "#,
            params![
                id,
                src_name.trim(),
                relation.trim(),
                dst_name.trim(),
                source_ring,
                weight,
                evidence,
                now
            ],
        )?;
        let actual_id: String = conn.query_row(
            "SELECT id FROM kg_edges WHERE src_name = ?1 AND relation = ?2 AND dst_name = ?3",
            params![src_name.trim(), relation.trim(), dst_name.trim()],
            |r| r.get(0),
        )?;
        Ok(actual_id)
    }

    /// Expands a 1-2 hop KG subgraph around entities matching `query` (including CJK intent anchors).
    pub fn expand_kg_subgraph(&self, query: &str, max_edges: usize) -> Result<Vec<KgEdge>> {
        let conn = self.conn.lock().unwrap();
        let q_lower = query.trim().to_lowercase();
        let terms = extract_query_terms(&q_lower);

        // 1. Find matching seed entity names
        let mut seed_names: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT name, lower(name), lower(entity_type), lower(summary) FROM kg_entities ORDER BY updated_at DESC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
            let mut scored: Vec<(String, f64)> = Vec::new();
            for (name, n_low, t_low, s_low) in rows.flatten() {
                let mut sc = 0.0_f64;
                if !q_lower.is_empty() && (n_low.contains(&q_lower) || q_lower.contains(&n_low)) {
                    sc += 4.0;
                }
                for (term, weight) in &terms {
                    if n_low.contains(term) {
                        sc += 2.0 * weight;
                    } else if s_low.contains(term) || t_low.contains(term) {
                        sc += 1.0 * weight;
                    }
                }
                if sc > 0.0 {
                    scored.push((name, sc));
                }
            }
            scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (name, _) in scored.into_iter().take(6) {
                seed_names.push(name);
            }
        }

        // If query asks about host or no specific entity matched, anchor on host & self nodes
        if seed_names.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT name FROM kg_entities WHERE entity_type IN ('host', 'self', 'project', 'interest') ORDER BY updated_at DESC LIMIT 4",
            )?;
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                seed_names.extend(rows.flatten());
            }
        }

        if seed_names.is_empty() {
            return Ok(Vec::new());
        }

        // 2. Collect 1-hop edges from seeds, then expand 2nd hop from discovered neighbors
        let mut edges_by_id: HashMap<String, KgEdge> = HashMap::new();
        let mut frontier = seed_names;
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();

        for _hop in 0..2 {
            let mut next_frontier = Vec::new();
            for node in frontier {
                if !visited.insert(node.clone()) {
                    continue;
                }
                let mut stmt = conn.prepare(
                    r#"
                    SELECT id, src_name, relation, dst_name, source_ring, weight, evidence, updated_at
                    FROM kg_edges
                    WHERE src_name = ?1 OR dst_name = ?1
                    ORDER BY weight DESC, updated_at DESC
                    LIMIT 12
                    "#,
                )?;
                let rows = stmt.query_map(params![node], |row| {
                    Ok(KgEdge {
                        id: row.get(0)?,
                        src_name: row.get(1)?,
                        relation: row.get(2)?,
                        dst_name: row.get(3)?,
                        source_ring: row.get(4)?,
                        weight: row.get(5)?,
                        evidence: row.get(6)?,
                        updated_at: row.get(7)?,
                    })
                })?;
                for edge in rows.flatten() {
                    if !visited.contains(&edge.src_name) {
                        next_frontier.push(edge.src_name.clone());
                    }
                    if !visited.contains(&edge.dst_name) {
                        next_frontier.push(edge.dst_name.clone());
                    }
                    edges_by_id.insert(edge.id.clone(), edge);
                }
            }
            frontier = next_frontier;
            if edges_by_id.len() >= max_edges * 2 {
                break;
            }
        }

        let mut out: Vec<KgEdge> = edges_by_id.into_values().collect();
        out.sort_by(|a, b| {
            b.weight
                .partial_cmp(&a.weight)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        out.truncate(max_edges);
        Ok(out)
    }


    /// Entities whose name or summary shares terms with `query`, best first. Unlike
    /// `expand_kg_subgraph` there is no fallback: no match means an empty result, so callers that
    /// relate knowledge to a situation never get unrelated anchor nodes.
    pub fn list_kg_entities(&self, entity_type: Option<&str>, limit: usize) -> Result<Vec<KgEntity>> {
        let conn = self.conn.lock().unwrap();
        let cap = limit.max(1) as i64;
        let mut out = Vec::new();
        if let Some(et) = entity_type {
            let mut stmt = conn.prepare(
                "SELECT id, name, entity_type, source_ring, summary, confidence, updated_at
                 FROM kg_entities WHERE lower(entity_type) = lower(?1)
                 ORDER BY confidence DESC, updated_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![et, cap], |row| {
                Ok(KgEntity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: row.get(2)?,
                    source_ring: row.get(3)?,
                    summary: row.get(4)?,
                    confidence: row.get(5)?,
                    updated_at: row.get(6)?,
                })
            })?;
            for r in rows.flatten() {
                out.push(r);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, name, entity_type, source_ring, summary, confidence, updated_at
                 FROM kg_entities ORDER BY confidence DESC, updated_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], |row| {
                Ok(KgEntity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: row.get(2)?,
                    source_ring: row.get(3)?,
                    summary: row.get(4)?,
                    confidence: row.get(5)?,
                    updated_at: row.get(6)?,
                })
            })?;
            for r in rows.flatten() {
                out.push(r);
            }
        }
        Ok(out)
    }


    pub fn search_kg_entities(&self, query: &str, limit: usize) -> Result<Vec<KgEntity>> {
        let terms = extract_query_terms(&query.trim().to_lowercase());
        if terms.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, entity_type, source_ring, summary, confidence, updated_at FROM kg_entities",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(KgEntity {
                id: row.get(0)?,
                name: row.get(1)?,
                entity_type: row.get(2)?,
                source_ring: row.get(3)?,
                summary: row.get(4)?,
                confidence: row.get(5)?,
                updated_at: row.get(6)?,
            })
        })?;
        let mut scored: Vec<(f64, KgEntity)> = Vec::new();
        for ent in rows.flatten() {
            let n_low = ent.name.to_lowercase();
            let s_low = ent.summary.to_lowercase();
            let mut sc = 0.0_f64;
            for (term, weight) in &terms {
                if n_low.contains(term) {
                    sc += 2.0 * weight;
                } else if s_low.contains(term) {
                    sc += weight;
                }
            }
            if sc > 0.0 {
                scored.push((sc, ent));
            }
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
        });
        Ok(scored.into_iter().take(limit).map(|(_, e)| e).collect())
    }

    /// Old surf notes stored before pages were digested: `external_topic` entities whose summary is
    /// still the raw "静默冲浪…" page excerpt, oldest first, with the page URL found in the summary.
    pub fn list_undigested_surf_entities(&self, limit: usize) -> Result<Vec<(String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT name, summary FROM kg_entities
            WHERE entity_type = 'external_topic' AND summary LIKE '静默冲浪%'
            ORDER BY updated_at ASC
            "#,
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for (name, summary) in rows.flatten() {
            if out.len() >= limit {
                break;
            }
            if let Some(url) = first_url_in(&summary) {
                out.push((name, url));
            }
        }
        Ok(out)
    }

    /// Retires every KG entity of `entity_type` whose summary matches the SQL LIKE `summary_like`
    /// (and their edges). Returns how many entities went.
    pub fn retire_kg_entities_like(&self, entity_type: &str, summary_like: &str) -> Result<usize> {
        let names: Vec<String> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt =
                conn.prepare("SELECT name FROM kg_entities WHERE entity_type = ?1 AND summary LIKE ?2")?;
            let rows = stmt.query_map(params![entity_type, summary_like], |r| r.get::<_, String>(0))?;
            rows.flatten().collect()
        };
        for n in &names {
            self.retire_kg_entity(n)?;
        }
        Ok(names.len())
    }

    /// Title of one indexed host artifact.
    pub fn host_artifact_title(&self, path: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row("SELECT title FROM host_artifacts WHERE path = ?1", params![path], |r| r.get(0))
            .optional()?)
    }

    /// Removes a KG entity and every edge touching it. Returns the number of rows removed.
    pub fn retire_kg_entity(&self, name: &str) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute("DELETE FROM kg_edges WHERE src_name = ?1 OR dst_name = ?1", params![name])?;
        Ok(n + conn.execute("DELETE FROM kg_entities WHERE name = ?1", params![name])?)
    }

    /// Deletes semantic facts with exactly this subject (their vectors and FTS rows go with them).
    pub fn delete_semantic_facts_by_subject(&self, subject: &str) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM semantic_fact_vectors WHERE fact_id IN (SELECT id FROM semantic_facts WHERE subject = ?1)",
            params![subject],
        )?;
        Ok(conn.execute("DELETE FROM semantic_facts WHERE subject = ?1", params![subject])?)
    }

    /// The strongest edges touching one entity (as source or destination).
    pub fn kg_edges_touching(&self, name: &str, limit: usize) -> Result<Vec<KgEdge>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, src_name, relation, dst_name, source_ring, weight, evidence, updated_at
            FROM kg_edges
            WHERE src_name = ?1 OR dst_name = ?1
            ORDER BY weight DESC, updated_at DESC
            LIMIT ?2
            "#,
        )?;
        let rows = stmt.query_map(params![name, limit as i64], |row| {
            Ok(KgEdge {
                id: row.get(0)?,
                src_name: row.get(1)?,
                relation: row.get(2)?,
                dst_name: row.get(3)?,
                source_ring: row.get(4)?,
                weight: row.get(5)?,
                evidence: row.get(6)?,
                updated_at: row.get(7)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    /// Identifies structural knowledge holes in the KG (dangling destinations or sparse 1-edge entities)
    /// so DaFeiYu's curiosity follows real epistemic gaps instead of random surfing!
    pub fn list_knowledge_holes(&self, limit: usize) -> Result<Vec<KnowledgeHole>> {
        let conn = self.conn.lock().unwrap();
        let mut holes = Vec::new();

        // 1. Dangling edge targets not yet modeled as full entities
        {
            let mut stmt = conn.prepare(
                r#"
                SELECT DISTINCT e.dst_name, e.source_ring
                FROM kg_edges e
                LEFT JOIN kg_entities ent ON ent.name = e.dst_name
                WHERE ent.id IS NULL
                ORDER BY e.updated_at DESC
                LIMIT ?1
                "#,
            )?;
            let rows = stmt.query_map(params![limit as i64], |row| {
                Ok(KnowledgeHole {
                    entity_name: row.get(0)?,
                    source_ring: row.get(1)?,
                    reason: "在关系边里出现过，但还没深入认识它".to_string(),
                })
            })?;
            holes.extend(rows.flatten());
        }

        // 2. Sparse entities with <= 1 connected edges
        if holes.len() < limit {
            let rem = (limit - holes.len()) as i64;
            let mut stmt = conn.prepare(
                r#"
                SELECT ent.name, ent.source_ring
                FROM kg_entities ent
                LEFT JOIN kg_edges e ON e.src_name = ent.name OR e.dst_name = ent.name
                GROUP BY ent.name
                HAVING COUNT(e.id) <= 1
                ORDER BY ent.updated_at ASC
                LIMIT ?1
                "#,
            )?;
            let rows = stmt.query_map(params![rem], |row| {
                Ok(KnowledgeHole {
                    entity_name: row.get(0)?,
                    source_ring: row.get(1)?,
                    reason: "孤立知识点，值得延伸探索关联".to_string(),
                })
            })?;
            holes.extend(rows.flatten());
        }

        Ok(holes)
    }

    /// Measures what fraction of DaFeiYu's worldview comes from independent external foraging
    /// & her own opinions/interests (anti-mirroring high-entropy health metric, 0.0..=1.0).
    pub fn external_entropy_ratio(&self) -> Result<f32> {
        let conn = self.conn.lock().unwrap();
        let ext_entities: i64 = conn.query_row(
            "SELECT COUNT(*) FROM kg_entities WHERE source_ring = 'external_web'",
            [],
            |r| r.get(0),
        )?;
        let total_entities: i64 = conn.query_row("SELECT COUNT(*) FROM kg_entities", [], |r| r.get(0))?;

        let ext_facts: i64 = conn.query_row(
            "SELECT COUNT(*) FROM semantic_facts WHERE category IN ('own_opinion', 'personal_interest', 'external_discovery')",
            [],
            |r| r.get(0),
        )?;
        let total_facts: i64 =
            conn.query_row("SELECT COUNT(*) FROM semantic_facts", [], |r| r.get(0))?;

        let num = (ext_entities + ext_facts) as f32;
        let den = (total_entities + total_facts).max(1) as f32;
        Ok((num / den).clamp(0.0, 1.0))
    }

    pub fn kg_stats(&self) -> Result<(usize, usize)> {
        let conn = self.conn.lock().unwrap();
        let entities: i64 = conn.query_row("SELECT COUNT(*) FROM kg_entities", [], |r| r.get(0))?;
        let edges: i64 = conn.query_row("SELECT COUNT(*) FROM kg_edges", [], |r| r.get(0))?;
        Ok((entities.max(0) as usize, edges.max(0) as usize))
    }

    // ---- Dimension 6: Deep Host Artifact Index & Dream Study Queue ----

    /// Registers or refreshes a host paper/note/project in the study queue.
    /// Preserves existing deep excerpts & `analyzed_stage` if the file's mtime has not changed!
    pub fn upsert_host_artifact(&self, rec: &HostArtifactRecord) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO host_artifacts (
                path, kind, title, domain, mtime_unix, size_bytes, excerpt, summary, analyzed_stage, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(path) DO UPDATE SET
                kind = excluded.kind,
                title = excluded.title,
                domain = excluded.domain,
                size_bytes = excluded.size_bytes,
                excerpt = CASE
                    WHEN host_artifacts.mtime_unix = excluded.mtime_unix AND length(host_artifacts.excerpt) > 0
                    THEN host_artifacts.excerpt
                    ELSE excluded.excerpt
                END,
                summary = CASE
                    WHEN host_artifacts.mtime_unix = excluded.mtime_unix AND length(host_artifacts.summary) > 0
                    THEN host_artifacts.summary
                    ELSE excluded.summary
                END,
                analyzed_stage = CASE
                    WHEN host_artifacts.mtime_unix = excluded.mtime_unix
                    THEN MAX(host_artifacts.analyzed_stage, excluded.analyzed_stage)
                    ELSE excluded.analyzed_stage
                END,
                mtime_unix = excluded.mtime_unix,
                updated_at = excluded.updated_at
            "#,
            params![
                rec.path,
                rec.kind,
                rec.title,
                rec.domain,
                rec.mtime_unix,
                rec.size_bytes,
                rec.excerpt,
                rec.summary,
                rec.analyzed_stage,
                now
            ],
        )?;
        Ok(())
    }

    pub fn update_host_artifact_analysis(
        &self,
        path: &str,
        excerpt: &str,
        summary: &str,
        stage: i64,
    ) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            UPDATE host_artifacts
            SET excerpt = CASE WHEN length(?2) > 0 THEN ?2 ELSE excerpt END,
                summary = CASE WHEN length(?3) > 0 THEN ?3 ELSE summary END,
                analyzed_stage = MAX(analyzed_stage, ?4),
                updated_at = ?5
            WHERE path = ?1
            "#,
            params![path, excerpt, summary, stage, now],
        )?;
        Ok(())
    }

    /// Lists artifacts currently at `exact_stage` (0 = awaiting deep reading, 1 = indexed & awaiting REM dream synthesis).
    pub fn list_host_artifacts_at_stage(
        &self,
        exact_stage: i64,
        limit: usize,
    ) -> Result<Vec<HostArtifactRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT path, kind, title, domain, mtime_unix, size_bytes, excerpt, summary, analyzed_stage, updated_at
            FROM host_artifacts
            WHERE analyzed_stage = ?1
            ORDER BY
                CASE kind
                    WHEN 'paper_pdf' THEN 1
                    WHEN 'research_note_md' THEN 2
                    WHEN 'code_project' THEN 3
                    ELSE 4
                END ASC,
                mtime_unix DESC
            LIMIT ?2
            "#,
        )?;
        let rows = stmt.query_map(params![exact_stage, limit as i64], row_to_artifact)?;
        Ok(rows.flatten().collect())
    }

    /// Hybrid FTS5 + CJK bigram search over the host's indexed papers, notes, and projects.
    pub fn search_host_artifacts(&self, query: &str, limit: usize) -> Result<Vec<HostArtifactRecord>> {
        let conn = self.conn.lock().unwrap();
        let q_lower = query.trim().to_lowercase();
        let mut scores: HashMap<String, f64> = HashMap::new();

        // 1. FTS5 BM25 leg
        let fts_q = sanitize_fts_query(query);
        if !fts_q.is_empty() {
            let mut stmt = conn.prepare(
                r#"
                SELECT a.path
                FROM host_artifacts_fts fts
                JOIN host_artifacts a ON a.rowid = fts.rowid
                WHERE host_artifacts_fts MATCH ?1
                ORDER BY bm25(host_artifacts_fts) ASC
                LIMIT 20
                "#,
            )?;
            if let Ok(rows) = stmt.query_map(params![fts_q], |r| r.get::<_, String>(0)) {
                for (rank, p_res) in rows.enumerate() {
                    if let Ok(p) = p_res {
                        *scores.entry(p).or_insert(0.0) += 1.5 / (20.0 + rank as f64);
                    }
                }
            }
        }

        // 2. CJK bigrams + ASCII tokens leg
        let terms = extract_query_terms(&q_lower);
        if !terms.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT path, lower(title), lower(domain), lower(excerpt), lower(summary) FROM host_artifacts",
            )?;
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            }) {
                for (path, title, domain, excerpt, summary) in rows.flatten() {
                    let mut sc = 0.0_f64;
                    for (term, weight) in &terms {
                        if title.contains(term) {
                            sc += 2.2 * weight;
                        } else if summary.contains(term) || domain.contains(term) {
                            sc += 1.4 * weight;
                        } else if excerpt.contains(term) {
                            sc += 0.9 * weight;
                        }
                    }
                    if sc > 0.0 {
                        *scores.entry(path).or_insert(0.0) += sc;
                    }
                }
            }
        }

        let mut ranked: Vec<(String, f64)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        ranked.truncate(limit);

        let mut out = Vec::with_capacity(ranked.len());
        let mut get_stmt = conn.prepare(
            r#"
            SELECT path, kind, title, domain, mtime_unix, size_bytes, excerpt, summary, analyzed_stage, updated_at
            FROM host_artifacts WHERE path = ?1
            "#,
        )?;
        for (path, _) in ranked {
            if let Ok(rec) = get_stmt.query_row(params![path], row_to_artifact) {
                out.push(rec);
            }
        }
        Ok(out)
    }

    /// Returns `(total_cataloged, excerpt_indexed_or_higher, dream_synthesized)`.
    pub fn host_artifact_stats(&self) -> Result<(usize, usize, usize)> {
        let conn = self.conn.lock().unwrap();
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM host_artifacts", [], |r| r.get(0))?;
        let indexed: i64 = conn.query_row(
            "SELECT COUNT(*) FROM host_artifacts WHERE analyzed_stage >= 1",
            [],
            |r| r.get(0),
        )?;
        let dreamed: i64 = conn.query_row(
            "SELECT COUNT(*) FROM host_artifacts WHERE analyzed_stage >= 2",
            [],
            |r| r.get(0),
        )?;
        Ok((
            total.max(0) as usize,
            indexed.max(0) as usize,
            dreamed.max(0) as usize,
        ))
    }
}

fn row_to_artifact(row: &rusqlite::Row<'_>) -> rusqlite::Result<HostArtifactRecord> {
    Ok(HostArtifactRecord {
        path: row.get(0)?,
        kind: row.get(1)?,
        title: row.get(2)?,
        domain: row.get(3)?,
        mtime_unix: row.get(4)?,
        size_bytes: row.get(5)?,
        excerpt: row.get(6)?,
        summary: row.get(7)?,
        analyzed_stage: row.get(8)?,
        updated_at: row.get(9)?,
    })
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

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

/// Extracts ASCII tokens, CJK bigrams, and Chinese intent-anchor synonyms for robust CJK recall.
pub(crate) fn extract_query_terms(q_lower: &str) -> Vec<(String, f64)> {
    let mut terms: Vec<(String, f64)> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. ASCII / alphanumeric tokens (len >= 2)
    for tok in q_lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-') {
        if tok.len() >= 2 && seen.insert(tok.to_string()) {
            terms.push((tok.to_string(), 1.2));
        }
    }

    // 2. CJK character bigrams (skip generic filler bigrams)
    let stop = ["的是", "什么", "怎么", "知道", "告诉", "一下", "可以", "不是", "我是", "你是"];
    let cjk_chars: Vec<char> = q_lower.chars().filter(|c| is_cjk(*c)).collect();
    for win in cjk_chars.windows(2) {
        let bi: String = win.iter().collect();
        if !stop.contains(&bi.as_str()) && seen.insert(bi.clone()) {
            terms.push((bi, 1.0));
        }
    }

    // 3. Semantic intent anchors for natural Chinese host/self questions
    let asks_about_host = q_lower.contains("我是")
        || q_lower.contains("做什么")
        || q_lower.contains("干什么")
        || q_lower.contains("干嘛")
        || q_lower.contains("职业")
        || q_lower.contains("工作")
        || q_lower.contains("我的电脑")
        || q_lower.contains("我平时")
        || q_lower.contains("我的项目")
        || q_lower.contains("主人");
    if asks_about_host {
        for anchor in [
            "主人", "项目", "技术栈", "开发", "论文", "研究", "生物", "电镜",
            "identity", "research", "project", "host_habitat",
        ] {
            if seen.insert(anchor.to_string()) {
                terms.push((anchor.to_string(), 1.35));
            }
        }
    }

    let asks_about_self = q_lower.contains("你是谁")
        || q_lower.contains("你自己")
        || q_lower.contains("大肥鱼")
        || q_lower.contains("你的看法")
        || q_lower.contains("你喜欢");
    if asks_about_self {
        for anchor in ["大肥鱼", "self_identity", "own_opinion", "personal_interest"] {
            if seen.insert(anchor.to_string()) {
                terms.push((anchor.to_string(), 1.2));
            }
        }
    }

    terms
}

pub(crate) fn sanitize_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect();
    tokens.join(" OR ")
}

/// First `http(s)://…` URL in a text, ending at whitespace, a non-ASCII char or a closing bracket/quote.
pub fn first_url_in(text: &str) -> Option<String> {
    let start = text.find("http")?;
    let tail = &text[start..];
    let end = tail
        .char_indices()
        .find(|(_, c)| c.is_whitespace() || !c.is_ascii() || matches!(c, ')' | '>' | '"' | '\''))
        .map(|(i, _)| i)
        .unwrap_or(tail.len());
    let url = &tail[..end];
    (url.starts_with("http://") || url.starts_with("https://")).then(|| url.to_string())
}

#[cfg(test)]
mod surf_note_tests {
    use super::*;

    #[test]
    fn undigested_surf_notes_are_listed_and_retired() {
        let store = MemoryStore::open_in_memory().unwrap();
        store
            .upsert_kg_entity("Rice - Wikipedia", "external_topic", "external_web", "静默冲浪看了「Rice」(https://en.wikipedia.org/wiki/Rice): Jump to content", 0.85)
            .unwrap();
        store.upsert_kg_entity("稻米", "external_topic", "external_web", "水稻是一年生禾本科作物", 0.85).unwrap();
        store.upsert_kg_edge("大肥鱼", "explored_independently", "Rice - Wikipedia", "external_web", 0.9, "x").unwrap();
        store.upsert_semantic_fact("personal_interest", "网上新发现：Rice - Wikipedia", "junk", 0.85, None).unwrap();

        let list = store.list_undigested_surf_entities(10).unwrap();
        assert_eq!(list, vec![("Rice - Wikipedia".to_string(), "https://en.wikipedia.org/wiki/Rice".to_string())]);

        assert_eq!(store.retire_kg_entity("Rice - Wikipedia").unwrap(), 2);
        assert_eq!(store.delete_semantic_facts_by_subject("网上新发现：Rice - Wikipedia").unwrap(), 1);
        assert!(store.list_undigested_surf_entities(10).unwrap().is_empty());
        assert!(store.search_semantic_facts("junk", 5).unwrap().is_empty());
    }
}
