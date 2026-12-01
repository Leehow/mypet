//! Personal Digital Life Storage Extensions for `MemoryStore`:
//! 1. **Memory Realm Isolation (`memory_realm`)**: strictly separates `real_experience`,
//!    `dream_reflection`, and `hypothetical_dream` so dream imaginations never contaminate factual recall.
//! 2. **Salience-Weighted Episodic & Semantic Retrieval**: activates full FTS5 + dense vector +
//!    `emotional_valence × recency × mood_congruence` search over `episodic_memories` and `semantic_facts`.
//! 3. **Autonomous Goals & Wishes (`autonomous_goals`)**: multi-day intrinsic goals driven by curiosity,
//!    mastery, expression, attachment, exploration, and autonomy.
//! 4. **Interests, Values & Opinion Evolution (`interests_values`, `opinion_history`)**: distinguishes
//!    `host` / `self` / `shared` interests & values, tracks `undecided` vs held stances, and records
//!    every opinion shift with its triggering experience (also syncing `own_opinion` into `semantic_facts`).
//! 5. **Personal Diary & Dream Journal (`pet_diary`)**: supports expression drive, daytime reflection,
//!    and realm-tagged dream diaries.
//! 6. **Five-Model Knowledge Graph & Relationship Milestones (`relationship_milestones`)**: partitions
//!    KG metrics across `self`, `user`, `world`, `environment`, and `relationship`, plus dynamic shared milestones.
//! 7. **Persistent Digital Self State (`digital_self_state`)**: key-value JSON persistence for `BioGenome`,
//!    slow-drifting long-term `PersonalityTraits`, and periodic physiological checkpoints.

use crate::embedder::{cosine_similarity, decode_vector_blob, embed_text, encode_vector_blob};
use crate::store::{
    extract_query_terms, sanitize_fts_query, EpisodicMemory, MemoryStore, SemanticFact,
};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub const REALM_REAL_EXPERIENCE: &str = "real_experience";
pub const REALM_DREAM_REFLECTION: &str = "dream_reflection";
pub const REALM_HYPOTHETICAL_DREAM: &str = "hypothetical_dream";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutonomousGoal {
    pub id: String,
    pub title: String,
    pub description: String,
    /// `curiosity` | `mastery` | `expression` | `attachment` | `exploration` | `autonomy` | `rest`
    pub motivation_source: String,
    /// `active` | `paused` | `completed` | `abandoned`
    pub status: String,
    /// Progress in 0.0..=1.0
    pub progress: f64,
    pub next_step: String,
    pub priority: f64,
    pub outcome_reflection: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InterestValueRecord {
    pub id: String,
    pub topic: String,
    /// `host` | `self` | `shared`
    pub owner_scope: String,
    /// `interest` | `value` | `stance`
    pub kind: String,
    pub stance_summary: String,
    /// `-1.0` (dislike/disagree) .. `0.0` (undecided) .. `+1.0` (strong affinity/endorsement)
    pub affinity: f64,
    pub confidence: f64,
    pub evidence_count: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpinionShiftRecord {
    pub id: String,
    pub topic: String,
    pub previous_view: String,
    pub new_view: String,
    pub trigger_reason: String,
    pub source_episode_id: Option<String>,
    pub shifted_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiaryEntry {
    pub id: String,
    pub entry_date: String,
    /// `daily_reflection` | `dream_diary` | `creative_note` | `emotion_digest`
    pub entry_kind: String,
    pub title: String,
    pub content: String,
    pub mood_label: String,
    /// `real_experience` | `dream_reflection` | `hypothetical_dream`
    pub memory_realm: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelationshipMilestone {
    pub id: String,
    /// `shared_memory` | `inside_joke` | `trust_shift` | `conflict_resolved` | `care_moment`
    pub kind: String,
    pub title: String,
    pub summary: String,
    /// `-1.0..=1.0`
    pub emotional_impact: f64,
    /// `-0.2..=0.2`
    pub trust_delta: f64,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FiveModelKgStats {
    pub self_entities: usize,
    pub user_entities: usize,
    pub world_entities: usize,
    pub environment_entities: usize,
    pub relationship_entities: usize,
    pub total_edges: usize,
    pub milestone_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecalledEpisode {
    pub episode: EpisodicMemory,
    pub relevance_score: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DialogTurn {
    pub id: i64,
    pub role: String,
    pub content: String,
    pub created_at: i64,
}

/// Initializes all Personal Digital Life tables and performs safe, idempotent migrations
/// on existing `memory.db` files.
pub(crate) fn init_digital_life_schema(conn: &Connection) -> Result<()> {
    // 1. Safe migration: add `memory_realm` column to `semantic_facts` if absent
    let has_realm = table_has_column(conn, "semantic_facts", "memory_realm")?;
    if !has_realm {
        conn.execute(
            "ALTER TABLE semantic_facts ADD COLUMN memory_realm TEXT NOT NULL DEFAULT 'real_experience'",
            [],
        )
        .context("migrate semantic_facts.memory_realm")?;
    }

    // 2. Safe migration: add `memory_realm` column to `episodic_memories` if absent
    let ep_has_realm = table_has_column(conn, "episodic_memories", "memory_realm")?;
    if !ep_has_realm {
        conn.execute(
            "ALTER TABLE episodic_memories ADD COLUMN memory_realm TEXT NOT NULL DEFAULT 'real_experience'",
            [],
        )
        .context("migrate episodic_memories.memory_realm")?;
    }

    // 3. Check if `episodic_memories_fts` is being created for the first time so we can backfill
    let had_ep_fts: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'episodic_memories_fts'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);

    conn.execute_batch(
        r#"
        -- Episodic FTS5 + dense vector index so concrete past memories are actually recalled!
        CREATE VIRTUAL TABLE IF NOT EXISTS episodic_memories_fts USING fts5(
            summary,
            content='episodic_memories',
            content_rowid='rowid',
            tokenize='unicode61'
        );

        CREATE TRIGGER IF NOT EXISTS episodic_memories_ai AFTER INSERT ON episodic_memories BEGIN
            INSERT INTO episodic_memories_fts(rowid, summary)
            VALUES (new.rowid, new.summary);
        END;

        CREATE TRIGGER IF NOT EXISTS episodic_memories_ad AFTER DELETE ON episodic_memories BEGIN
            INSERT INTO episodic_memories_fts(episodic_memories_fts, rowid, summary)
            VALUES ('delete', old.rowid, old.summary);
        END;

        CREATE TRIGGER IF NOT EXISTS episodic_memories_au AFTER UPDATE ON episodic_memories BEGIN
            INSERT INTO episodic_memories_fts(episodic_memories_fts, rowid, summary)
            VALUES ('delete', old.rowid, old.summary);
            INSERT INTO episodic_memories_fts(rowid, summary)
            VALUES (new.rowid, new.summary);
        END;

        CREATE TABLE IF NOT EXISTS episodic_memory_vectors (
            episode_id TEXT PRIMARY KEY REFERENCES episodic_memories(id) ON DELETE CASCADE,
            vector_blob BLOB NOT NULL
        );

        -- Autonomous multi-day goals & wishes
        CREATE TABLE IF NOT EXISTS autonomous_goals (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            description TEXT NOT NULL,
            motivation_source TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'active',
            progress REAL NOT NULL DEFAULT 0.0,
            next_step TEXT NOT NULL DEFAULT '',
            priority REAL NOT NULL DEFAULT 0.6,
            outcome_reflection TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            completed_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_autonomous_goals_status ON autonomous_goals(status, priority DESC);

        -- Distinct Host vs Self vs Shared interests, values, and stances
        CREATE TABLE IF NOT EXISTS interests_values (
            id TEXT PRIMARY KEY,
            topic TEXT NOT NULL,
            owner_scope TEXT NOT NULL,
            kind TEXT NOT NULL,
            stance_summary TEXT NOT NULL,
            affinity REAL NOT NULL DEFAULT 0.5,
            confidence REAL NOT NULL DEFAULT 0.7,
            evidence_count INTEGER NOT NULL DEFAULT 1,
            updated_at INTEGER NOT NULL,
            UNIQUE(topic, owner_scope, kind)
        );
        CREATE INDEX IF NOT EXISTS idx_interests_values_scope ON interests_values(owner_scope, kind, affinity DESC);

        -- What DaFeiYu actually went off to explore during idle curiosity, so topic choice can favour
        -- novelty and avoid locking onto one subject (persisted across restarts).
        CREATE TABLE IF NOT EXISTS curiosity_visits (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            topic TEXT NOT NULL,
            family TEXT NOT NULL,
            visited_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_curiosity_visits_time ON curiosity_visits(visited_at DESC);

        -- Opinion & worldview evolution history
        CREATE TABLE IF NOT EXISTS opinion_history (
            id TEXT PRIMARY KEY,
            topic TEXT NOT NULL,
            previous_view TEXT NOT NULL,
            new_view TEXT NOT NULL,
            trigger_reason TEXT NOT NULL,
            source_episode_id TEXT,
            shifted_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_opinion_history_time ON opinion_history(shifted_at DESC);

        -- Personal diary & dream journal with strict memory_realm tagging
        CREATE TABLE IF NOT EXISTS pet_diary (
            id TEXT PRIMARY KEY,
            entry_date TEXT NOT NULL,
            entry_kind TEXT NOT NULL,
            title TEXT NOT NULL,
            content TEXT NOT NULL,
            mood_label TEXT NOT NULL DEFAULT '',
            memory_realm TEXT NOT NULL DEFAULT 'real_experience',
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_pet_diary_time ON pet_diary(created_at DESC);

        -- Dynamic Relationship Model milestones (inside jokes, care moments, conflicts resolved, trust shifts)
        CREATE TABLE IF NOT EXISTS relationship_milestones (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            summary TEXT NOT NULL,
            emotional_impact REAL NOT NULL DEFAULT 0.5,
            trust_delta REAL NOT NULL DEFAULT 0.02,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_relationship_milestones_time ON relationship_milestones(created_at DESC);

        -- Persistent JSON key-value store for BioGenome, SlowPersonalityTraits, and physiological checkpoints
        CREATE TABLE IF NOT EXISTS digital_self_state (
            state_key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );

        -- Persistent multi-turn conversation log so continuity survives desktop heartbeats,
        -- long pauses (>15m), hot-swaps, and app restarts!
        CREATE TABLE IF NOT EXISTS dialog_turns (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_dialog_turns_time ON dialog_turns(created_at DESC, id DESC);
        "#,
    )
    .context("initialize Personal Digital Life schema")?;

    if !had_ep_fts {
        let _ = conn.execute(
            "INSERT INTO episodic_memories_fts(episodic_memories_fts) VALUES('rebuild')",
            [],
        );
    }

    Ok(())
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for name in rows.flatten() {
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

impl MemoryStore {
    // ---- Persistent Key-Value Self State (BioGenome, SlowPersonalityTraits, Checkpoints) ----

    pub fn set_self_state_json(&self, key: &str, value_json: &str) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO digital_self_state (state_key, value_json, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(state_key) DO UPDATE SET
                value_json = excluded.value_json,
                updated_at = excluded.updated_at
            "#,
            params![key, value_json, now],
        )?;
        Ok(())
    }

    pub fn get_self_state_json(&self, key: &str) -> Result<Option<(String, i64)>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT value_json, updated_at FROM digital_self_state WHERE state_key = ?1",
            params![key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(Into::into)
    }

    // ---- Realm-Tagged Semantic Facts & Salience-Weighted Retrieval ----

    /// Upserts a semantic fact with an explicit `memory_realm` (`real_experience` | `dream_reflection` | `hypothetical_dream`).
    pub fn upsert_semantic_fact_in_realm(
        &self,
        category: &str,
        subject: &str,
        content: &str,
        confidence: f64,
        source_episode_id: Option<&str>,
        memory_realm: &str,
    ) -> Result<String> {
        let id = self.upsert_semantic_fact(category, subject, content, confidence, source_episode_id)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE semantic_facts SET memory_realm = ?1 WHERE id = ?2",
            params![memory_realm, id],
        )?;
        Ok(id)
    }

    /// Enhances hybrid semantic retrieval with **confidence × recency × emotional salience** weighting,
    /// while strictly excluding `hypothetical_dream` entries from factual recall.
    pub fn search_semantic_facts_salient(
        &self,
        query: &str,
        top_k: usize,
        exclude_hypothetical: bool,
    ) -> Result<Vec<SemanticFact>> {
        let candidates = self.search_semantic_facts(query, (top_k * 3).max(12))?;
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();

        let mut scored: Vec<(f64, SemanticFact)> = Vec::with_capacity(candidates.len());
        for mut fact in candidates {
            let realm: String = conn
                .query_row(
                    "SELECT COALESCE(memory_realm, 'real_experience') FROM semantic_facts WHERE id = ?1",
                    params![fact.id],
                    |r| r.get(0),
                )
                .unwrap_or_else(|_| REALM_REAL_EXPERIENCE.to_string());

            if exclude_hypothetical && realm == REALM_HYPOTHETICAL_DREAM {
                continue;
            }

            let age_days = ((now - fact.updated_at).max(0) as f64) / 86_400.0;
            // Gentle Ebbinghaus-like recency retention floor (never drops below 0.55 for high-confidence core memories)
            let recency_mult = 0.55 + 0.45 * (-age_days / 21.0).exp();
            let confidence_mult = 0.65 + 0.35 * fact.confidence.clamp(0.1, 1.0);
            let realm_mult = match realm.as_str() {
                REALM_REAL_EXPERIENCE => 1.0,
                REALM_DREAM_REFLECTION => 0.85,
                _ => 0.55,
            };
            let adjusted = fact.rrf_score * recency_mult * confidence_mult * realm_mult;
            fact.rrf_score = adjusted;
            scored.push((adjusted, fact));
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored.into_iter().take(top_k).map(|(_, f)| f).collect())
    }

    // ---- Episodic Memory Indexing & Emotional-Salience Recall ----

    /// Records a realm-tagged episode and indexes its dense vector immediately for fast recall.
    pub fn record_episode_in_realm(
        &self,
        summary: &str,
        raw_trace: &str,
        emotional_valence: f64,
        memory_realm: &str,
    ) -> Result<String> {
        let id = self.record_episode(summary, raw_trace, emotional_valence)?;
        let vec_blob = encode_vector_blob(&embed_text(summary));
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE episodic_memories SET memory_realm = ?1 WHERE id = ?2",
            params![memory_realm, id],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO episodic_memory_vectors (episode_id, vector_blob) VALUES (?1, ?2)",
            params![id, vec_blob],
        )?;
        Ok(id)
    }

    /// Hybrid FTS5 + CJK bigram + dense vector recall over concrete `episodic_memories`,
    /// weighted by **emotional salience**, **recency**, and **mood congruence** (`current_mood_valence` in 0..1).
    /// Strictly filters out `hypothetical_dream` so dream scenarios are never misremembered as real events.
    pub fn search_episodic_memories(
        &self,
        query: &str,
        top_k: usize,
        current_mood_valence: f64,
    ) -> Result<Vec<RecalledEpisode>> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Utc::now().timestamp();
        let k_const = 40.0_f64;
        let mut rrf: HashMap<String, f64> = HashMap::new();

        // 1. FTS5 leg
        let fts_q = sanitize_fts_query(query);
        if !fts_q.is_empty() {
            if let Ok(mut stmt) = conn.prepare(
                r#"
                SELECT e.id
                FROM episodic_memories_fts fts
                JOIN episodic_memories e ON e.rowid = fts.rowid
                WHERE episodic_memories_fts MATCH ?1
                  AND COALESCE(e.memory_realm, 'real_experience') = 'real_experience'
                ORDER BY bm25(episodic_memories_fts) ASC
                LIMIT 24
                "#,
            ) {
                if let Ok(rows) = stmt.query_map(params![fts_q], |r| r.get::<_, String>(0)) {
                    for (rank, id_res) in rows.enumerate() {
                        if let Ok(id) = id_res {
                            *rrf.entry(id).or_insert(0.0) += 1.2 / (k_const + (rank + 1) as f64);
                        }
                    }
                }
            }
        }

        // 2. CJK bigram & recent real episode leg (also catches episodes written before vector index existed)
        let q_lower = query.trim().to_lowercase();
        let terms = extract_query_terms(&q_lower);
        let q_vec = embed_text(query);

        let mut stmt = conn.prepare(
            r#"
            SELECT e.id, e.started_at, e.summary, e.raw_trace_compressed, e.emotional_valence,
                   e.consolidated, v.vector_blob
            FROM episodic_memories e
            LEFT JOIN episodic_memory_vectors v ON v.episode_id = e.id
            WHERE COALESCE(e.memory_realm, 'real_experience') = 'real_experience'
            ORDER BY e.started_at DESC
            LIMIT 240
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            let blob: Option<Vec<u8>> = row.get(3)?;
            let raw_trace = blob
                .and_then(|b| zstd::decode_all(b.as_slice()).ok())
                .and_then(|v| String::from_utf8(v).ok())
                .unwrap_or_default();
            let vec_blob: Option<Vec<u8>> = row.get(6)?;
            Ok((
                EpisodicMemory {
                    id: row.get(0)?,
                    started_at: row.get(1)?,
                    summary: row.get(2)?,
                    raw_trace,
                    emotional_valence: row.get(4)?,
                    consolidated: row.get::<_, i64>(5)? != 0,
                },
                vec_blob,
            ))
        })?;

        let mut scored: Vec<RecalledEpisode> = Vec::new();
        for (ep, vec_blob) in rows.flatten() {
            let sum_lower = ep.summary.to_lowercase();
            let mut lexical = *rrf.get(&ep.id).unwrap_or(&0.0) * 18.0;
            for (term, weight) in &terms {
                if sum_lower.contains(term) {
                    lexical += 0.35 * weight;
                }
            }
            let sim = match vec_blob {
                Some(b) => cosine_similarity(&q_vec, &decode_vector_blob(&b)) as f64,
                None => cosine_similarity(&q_vec, &embed_text(&ep.summary)) as f64,
            };
            let base_match = lexical + sim.max(0.0) * 1.15;
            if base_match < 0.14 {
                continue;
            }

            let age_days = ((now - ep.started_at).max(0) as f64) / 86_400.0;
            let recency = 0.45 + 0.55 * (-age_days / 14.0).exp();
            // High emotional salience (either intense joy or intense stress/correction) stays memorable longer
            let salience = 0.65 + 0.50 * ep.emotional_valence.clamp(0.0, 1.0);
            // Subtle mood-congruent retrieval boost
            let mood_congruence =
                1.0 + 0.15 * (1.0 - (ep.emotional_valence - current_mood_valence).abs().clamp(0.0, 1.0));
            let final_score = base_match * recency * salience * mood_congruence;
            scored.push(RecalledEpisode {
                episode: ep,
                relevance_score: final_score,
            });
        }

        scored.sort_by(|a, b| {
            b.relevance_score
                .partial_cmp(&a.relevance_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        scored.truncate(top_k);
        Ok(scored)
    }

    /// Lists unconsolidated real episodes for intelligent NREM/REM replay & emotional digestion.
    pub fn list_unconsolidated_episodes(&self, limit: usize) -> Result<Vec<EpisodicMemory>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, started_at, summary, raw_trace_compressed, emotional_valence, consolidated
            FROM episodic_memories
            WHERE consolidated = 0
              AND COALESCE(memory_realm, 'real_experience') = 'real_experience'
            ORDER BY emotional_valence DESC, started_at DESC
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

    /// Lists recent real episodes within the last `hours` hours for REM daytime replay & reflection.
    pub fn list_episodes_since_hours(&self, hours: i64, limit: usize) -> Result<Vec<EpisodicMemory>> {
        let cutoff = chrono::Utc::now().timestamp() - hours.max(1) * 3600;
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, started_at, summary, raw_trace_compressed, emotional_valence, consolidated
            FROM episodic_memories
            WHERE started_at >= ?1
              AND COALESCE(memory_realm, 'real_experience') = 'real_experience'
            ORDER BY emotional_valence DESC, started_at DESC
            LIMIT ?2
            "#,
        )?;
        let rows = stmt.query_map(params![cutoff, limit as i64], |row| {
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

    pub fn mark_episodes_consolidated(&self, ids: &[String]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().unwrap();
        let mut count = 0usize;
        for id in ids {
            count += conn.execute(
                "UPDATE episodic_memories SET consolidated = 1 WHERE id = ?1",
                params![id],
            )?;
        }
        Ok(count)
    }

    // ---- Autonomous Goals & Wishes ----

    pub fn upsert_autonomous_goal(
        &self,
        title: &str,
        description: &str,
        motivation_source: &str,
        next_step: &str,
        priority: f64,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let clean_title = title.trim();
        let conn = self.conn.lock().unwrap();
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM autonomous_goals WHERE lower(title) = lower(?1) AND status = 'active' LIMIT 1",
                params![clean_title],
                |r| r.get(0),
            )
            .optional()?;

        if let Some(eid) = existing {
            conn.execute(
                r#"
                UPDATE autonomous_goals
                SET description = ?1, motivation_source = ?2, next_step = ?3,
                    priority = MAX(priority, ?4), updated_at = ?5
                WHERE id = ?6
                "#,
                params![
                    description.trim(),
                    motivation_source.trim(),
                    next_step.trim(),
                    priority.clamp(0.1, 1.0),
                    now,
                    eid
                ],
            )?;
            Ok(eid)
        } else {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                r#"
                INSERT INTO autonomous_goals (
                    id, title, description, motivation_source, status, progress,
                    next_step, priority, outcome_reflection, created_at, updated_at, completed_at
                )
                VALUES (?1, ?2, ?3, ?4, 'active', 0.0, ?5, ?6, '', ?7, ?7, NULL)
                "#,
                params![
                    id,
                    clean_title,
                    description.trim(),
                    motivation_source.trim(),
                    next_step.trim(),
                    priority.clamp(0.1, 1.0),
                    now
                ],
            )?;
            Ok(id)
        }
    }

    pub fn advance_autonomous_goal(
        &self,
        goal_id: &str,
        delta_progress: f64,
        new_next_step: Option<&str>,
        reflection: Option<&str>,
    ) -> Result<bool> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        let current_prog: Option<f64> = conn
            .query_row(
                "SELECT progress FROM autonomous_goals WHERE id = ?1",
                params![goal_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(prev) = current_prog else {
            return Ok(false);
        };
        let next_prog = (prev + delta_progress).clamp(0.0, 1.0);
        let completed = next_prog >= 0.99;
        let status = if completed { "completed" } else { "active" };
        let completed_at = if completed { Some(now) } else { None };
        conn.execute(
            r#"
            UPDATE autonomous_goals
            SET progress = ?1,
                status = ?2,
                next_step = COALESCE(?3, next_step),
                outcome_reflection = CASE WHEN ?4 IS NOT NULL AND length(?4) > 0 THEN ?4 ELSE outcome_reflection END,
                updated_at = ?5,
                completed_at = COALESCE(?6, completed_at)
            WHERE id = ?7
            "#,
            params![
                next_prog,
                status,
                new_next_step,
                reflection,
                now,
                completed_at,
                goal_id
            ],
        )?;
        Ok(completed)
    }

    pub fn list_autonomous_goals(&self, status: Option<&str>, limit: usize) -> Result<Vec<AutonomousGoal>> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(st) = status {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, title, description, motivation_source, status, progress,
                       next_step, priority, outcome_reflection, created_at, updated_at, completed_at
                FROM autonomous_goals
                WHERE status = ?1
                ORDER BY priority DESC, updated_at DESC
                LIMIT ?2
                "#,
            )?;
            let rows = stmt.query_map(params![st, limit as i64], row_to_goal)?;
            out.extend(rows.flatten());
        } else {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, title, description, motivation_source, status, progress,
                       next_step, priority, outcome_reflection, created_at, updated_at, completed_at
                FROM autonomous_goals
                ORDER BY CASE status WHEN 'active' THEN 0 ELSE 1 END ASC, priority DESC, updated_at DESC
                LIMIT ?1
                "#,
            )?;
            let rows = stmt.query_map(params![limit as i64], row_to_goal)?;
            out.extend(rows.flatten());
        }
        Ok(out)
    }

    // ---- Interests, Values & Opinion Evolution ----

    /// Upserts a distinct `host` / `self` / `shared` interest, value, or stance.
    /// When a `self` opinion/stance meaningfully evolves, automatically logs an `OpinionShiftRecord`
    /// and syncs into `semantic_facts` under `own_opinion` / `personal_interest`!
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_interest_or_value(
        &self,
        topic: &str,
        owner_scope: &str,
        kind: &str,
        stance_summary: &str,
        affinity: f64,
        confidence: f64,
        trigger_reason: Option<&str>,
        source_episode_id: Option<&str>,
    ) -> Result<(String, bool)> {
        let now = chrono::Utc::now().timestamp();
        let clean_topic = topic.trim();
        let clean_stance = stance_summary.trim();
        let clamped_aff = affinity.clamp(-1.0, 1.0);
        let clamped_conf = confidence.clamp(0.1, 1.0);

        let (id, shifted) = {
            let conn = self.conn.lock().unwrap();
            let existing: Option<(String, String, f64, i64)> = conn
                .query_row(
                    r#"
                    SELECT id, stance_summary, affinity, evidence_count
                    FROM interests_values
                    WHERE topic = ?1 AND owner_scope = ?2 AND kind = ?3
                    "#,
                    params![clean_topic, owner_scope, kind],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;

            if let Some((eid, prev_stance, prev_aff, ev_count)) = existing {
                // Blend affinity slowly so opinions & tastes evolve smoothly instead of flipping wildly
                let blended_aff = (prev_aff * 0.72 + clamped_aff * 0.28).clamp(-1.0, 1.0);
                let stance_changed = !clean_stance.is_empty()
                    && !prev_stance.is_empty()
                    && prev_stance != clean_stance
                    && ((prev_aff - clamped_aff).abs() >= 0.22
                        || prev_stance.chars().take(12).collect::<String>()
                            != clean_stance.chars().take(12).collect::<String>());

                conn.execute(
                    r#"
                    UPDATE interests_values
                    SET stance_summary = ?1,
                        affinity = ?2,
                        confidence = MAX(confidence, ?3),
                        evidence_count = ?4,
                        updated_at = ?5
                    WHERE id = ?6
                    "#,
                    params![
                        if clean_stance.is_empty() {
                            &prev_stance
                        } else {
                            clean_stance
                        },
                        blended_aff,
                        clamped_conf,
                        ev_count + 1,
                        now,
                        eid
                    ],
                )?;

                if stance_changed && owner_scope == "self" {
                    let shift_id = Uuid::new_v4().to_string();
                    conn.execute(
                        r#"
                        INSERT INTO opinion_history (
                            id, topic, previous_view, new_view, trigger_reason, source_episode_id, shifted_at
                        )
                        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                        "#,
                        params![
                            shift_id,
                            clean_topic,
                            prev_stance,
                            clean_stance,
                            trigger_reason.unwrap_or("经历与思考后的自然演化"),
                            source_episode_id,
                            now
                        ],
                    )?;
                }
                (eid, stance_changed)
            } else {
                let new_id = Uuid::new_v4().to_string();
                conn.execute(
                    r#"
                    INSERT INTO interests_values (
                        id, topic, owner_scope, kind, stance_summary, affinity, confidence, evidence_count, updated_at
                    )
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8)
                    "#,
                    params![
                        new_id,
                        clean_topic,
                        owner_scope,
                        kind,
                        clean_stance,
                        clamped_aff,
                        clamped_conf,
                        now
                    ],
                )?;
                (new_id, false)
            }
        };

        // Sync `self` opinions & interests into `semantic_facts` so core persona recall stays unified!
        if owner_scope == "self" {
            let fact_cat = if kind == "interest" {
                "personal_interest"
            } else {
                "own_opinion"
            };
            let subject = format!("关于「{clean_topic}」的个人{}", if kind == "interest" { "兴趣" } else { "看法" });
            let _ = self.upsert_semantic_fact_in_realm(
                fact_cat,
                &subject,
                clean_stance,
                clamped_conf,
                source_episode_id,
                REALM_REAL_EXPERIENCE,
            );
        }

        Ok((id, shifted))
    }

    pub fn list_interests_values(
        &self,
        owner_scope: Option<&str>,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<InterestValueRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut sql = String::from(
            "SELECT id, topic, owner_scope, kind, stance_summary, affinity, confidence, evidence_count, updated_at FROM interests_values WHERE 1=1",
        );
        let mut dyn_params: Vec<String> = Vec::new();
        if let Some(sc) = owner_scope {
            sql.push_str(" AND owner_scope = ?");
            dyn_params.push(sc.to_string());
        }
        if let Some(k) = kind {
            sql.push_str(" AND kind = ?");
            dyn_params.push(k.to_string());
        }
        sql.push_str(" ORDER BY abs(affinity) DESC, updated_at DESC LIMIT ");
        sql.push_str(&(limit.max(1)).to_string());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(dyn_params.iter()), |row| {
            Ok(InterestValueRecord {
                id: row.get(0)?,
                topic: row.get(1)?,
                owner_scope: row.get(2)?,
                kind: row.get(3)?,
                stance_summary: row.get(4)?,
                affinity: row.get(5)?,
                confidence: row.get(6)?,
                evidence_count: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    // ---- Interest diversity: visit log, habituation & slow forgetting ----

    /// Logs one idle-curiosity excursion (`topic` + coarse `family`, e.g. `ocean`, `space`).
    pub fn log_curiosity_visit(&self, topic: &str, family: &str) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO curiosity_visits (topic, family, visited_at) VALUES (?1, ?2, ?3)",
            params![topic.trim(), family.trim(), now],
        )?;
        // Keep the log small: only the most recent 200 excursions matter for novelty.
        conn.execute(
            "DELETE FROM curiosity_visits WHERE id NOT IN (SELECT id FROM curiosity_visits ORDER BY id DESC LIMIT 200)",
            [],
        )?;
        Ok(())
    }

    /// Most recent excursions first: `(topic, family, visited_at)`.
    pub fn recent_curiosity_visits(&self, limit: usize) -> Result<Vec<(String, String, i64)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT topic, family, visited_at FROM curiosity_visits ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.flatten().collect())
    }

    /// Habituation ("看腻了"): scales down the affinity of the pet's own interests whose topic contains
    /// any of `keywords`, never below `floor`. Returns the number of interests softened.
    pub fn habituate_self_interests(&self, keywords: &[&str], factor: f64, floor: f64) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let mut total = 0usize;
        for kw in keywords.iter().map(|k| k.trim()).filter(|k| !k.is_empty()) {
            total += conn.execute(
                r#"
                UPDATE interests_values
                SET affinity = MAX(?1, affinity * ?2)
                WHERE owner_scope = 'self' AND kind = 'interest' AND affinity > ?1
                  AND lower(topic || ' ' || stance_summary) LIKE '%' || lower(?3) || '%'
                "#,
                params![floor, factor, kw],
            )?;
        }
        Ok(total)
    }

    /// Lowers the priority of active goals mentioning any of `keywords` so goal rotation reaches others.
    pub fn deprioritize_goals_matching(&self, keywords: &[&str], delta: f64, floor: f64) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let mut total = 0usize;
        for kw in keywords.iter().map(|k| k.trim()).filter(|k| !k.is_empty()) {
            total += conn.execute(
                r#"
                UPDATE autonomous_goals
                SET priority = MAX(?1, priority - ?2)
                WHERE status = 'active' AND priority > ?1
                  AND lower(title || ' ' || description) LIKE '%' || lower(?3) || '%'
                "#,
                params![floor, delta, kw],
            )?;
        }
        Ok(total)
    }

    /// Slow forgetting: own interests that have not been touched for `stale_secs` drift down by `factor`
    /// (never below `floor`) so old fixations fade and newer interests get room.
    pub fn decay_stale_self_interests(&self, stale_secs: i64, factor: f64, floor: f64) -> Result<usize> {
        let cutoff = chrono::Utc::now().timestamp() - stale_secs.max(0);
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            r#"
            UPDATE interests_values
            SET affinity = MAX(?1, affinity * ?2)
            WHERE owner_scope = 'self' AND kind = 'interest' AND affinity > ?1 AND updated_at < ?3
            "#,
            params![floor, factor, cutoff],
        )?;
        Ok(n)
    }

    pub fn recent_opinion_shifts(&self, limit: usize) -> Result<Vec<OpinionShiftRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, topic, previous_view, new_view, trigger_reason, source_episode_id, shifted_at
            FROM opinion_history
            ORDER BY shifted_at DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(OpinionShiftRecord {
                id: row.get(0)?,
                topic: row.get(1)?,
                previous_view: row.get(2)?,
                new_view: row.get(3)?,
                trigger_reason: row.get(4)?,
                source_episode_id: row.get(5)?,
                shifted_at: row.get(6)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    // ---- Personal Diary & Dream Journal ----

    pub fn record_diary_entry(
        &self,
        entry_kind: &str,
        title: &str,
        content: &str,
        mood_label: &str,
        memory_realm: &str,
    ) -> Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();
        let entry_date = chrono::Local::now().format("%Y-%m-%d").to_string();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO pet_diary (id, entry_date, entry_kind, title, content, mood_label, memory_realm, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            "#,
            params![
                id,
                entry_date,
                entry_kind,
                title.trim(),
                content.trim(),
                mood_label.trim(),
                memory_realm,
                now
            ],
        )?;
        Ok(id)
    }

    pub fn recent_diary_entries(&self, limit: usize) -> Result<Vec<DiaryEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, entry_date, entry_kind, title, content, mood_label, memory_realm, created_at
            FROM pet_diary
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(DiaryEntry {
                id: row.get(0)?,
                entry_date: row.get(1)?,
                entry_kind: row.get(2)?,
                title: row.get(3)?,
                content: row.get(4)?,
                mood_label: row.get(5)?,
                memory_realm: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn count_diary_entries_today(&self) -> Result<usize> {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let conn = self.conn.lock().unwrap();
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pet_diary WHERE entry_date = ?1",
            params![today],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    // ---- Five-Model Knowledge Graph & Relationship Milestones ----

    pub fn record_relationship_milestone(
        &self,
        kind: &str,
        title: &str,
        summary: &str,
        emotional_impact: f64,
        trust_delta: f64,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let clean_title = title.trim();
        let conn = self.conn.lock().unwrap();
        // Avoid duplicate milestone spam on the same title within 12 hours
        let recent_dup: Option<String> = conn
            .query_row(
                "SELECT id FROM relationship_milestones WHERE lower(title) = lower(?1) AND created_at > ?2 LIMIT 1",
                params![clean_title, now - 43_200],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(eid) = recent_dup {
            return Ok(eid);
        }

        let id = Uuid::new_v4().to_string();
        conn.execute(
            r#"
            INSERT INTO relationship_milestones (id, kind, title, summary, emotional_impact, trust_delta, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            "#,
            params![
                id,
                kind,
                clean_title,
                summary.trim(),
                emotional_impact.clamp(-1.0, 1.0),
                trust_delta.clamp(-0.2, 0.2),
                now
            ],
        )?;
        Ok(id)
    }

    pub fn recent_relationship_milestones(&self, limit: usize) -> Result<Vec<RelationshipMilestone>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, kind, title, summary, emotional_impact, trust_delta, created_at
            FROM relationship_milestones
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(RelationshipMilestone {
                id: row.get(0)?,
                kind: row.get(1)?,
                title: row.get(2)?,
                summary: row.get(3)?,
                emotional_impact: row.get(4)?,
                trust_delta: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    /// Computes cumulative relationship trust score (0.15..=0.98) anchored at 0.55 plus milestone deltas.
    pub fn relationship_trust_score(&self) -> Result<f32> {
        let conn = self.conn.lock().unwrap();
        let delta_sum: f64 = conn.query_row(
            "SELECT COALESCE(SUM(trust_delta), 0.0) FROM relationship_milestones",
            [],
            |r| r.get(0),
        )?;
        Ok((0.55 + delta_sum as f32).clamp(0.15, 0.98))
    }

    /// Returns Knowledge Graph statistics partitioned across the **Five Cognitive Models**:
    /// - `self`: Self Model (`source_ring = 'self'`)
    /// - `user`: User Model (`source_ring IN ('user', 'host')` excluding environment types)
    /// - `world`: World Model (`source_ring IN ('world', 'external_web')`)
    /// - `environment`: Environment Model (`source_ring = 'environment'` or app/tool/file entities)
    /// - `relationship`: Relationship Model (`source_ring = 'relationship'` + `relationship_milestones`)
    pub fn kg_stats_five_models(&self) -> Result<FiveModelKgStats> {
        let conn = self.conn.lock().unwrap();
        let self_n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM kg_entities WHERE source_ring = 'self'",
            [],
            |r| r.get(0),
        )?;
        let env_n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM kg_entities WHERE source_ring = 'environment' OR entity_type IN ('cli_tool', 'app', 'habitat', 'file_zone')",
            [],
            |r| r.get(0),
        )?;
        let rel_n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM kg_entities WHERE source_ring = 'relationship' OR entity_type IN ('relationship', 'milestone', 'inside_joke')",
            [],
            |r| r.get(0),
        )?;
        let world_n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM kg_entities WHERE source_ring IN ('world', 'external_web')",
            [],
            |r| r.get(0),
        )?;
        let user_n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM kg_entities WHERE source_ring IN ('user', 'host') AND entity_type NOT IN ('cli_tool', 'app', 'habitat', 'file_zone', 'relationship', 'milestone', 'inside_joke')",
            [],
            |r| r.get(0),
        )?;
        let edges: i64 = conn.query_row("SELECT COUNT(*) FROM kg_edges", [], |r| r.get(0))?;
        let milestones: i64 =
            conn.query_row("SELECT COUNT(*) FROM relationship_milestones", [], |r| r.get(0))?;

        Ok(FiveModelKgStats {
            self_entities: self_n.max(0) as usize,
            user_entities: user_n.max(0) as usize,
            world_entities: world_n.max(0) as usize,
            environment_entities: env_n.max(0) as usize,
            relationship_entities: rel_n.max(0) as usize,
            total_edges: edges.max(0) as usize,
            milestone_count: milestones.max(0) as usize,
        })
    }

    // ---- Persistent Multi-Turn Conversation Continuity (`dialog_turns`) ----

    /// Persists a genuine conversational turn (`"user"` or `"assistant"`) to SQLite.
    /// Deduplicates identical consecutive `(role, content)` entries within 5 seconds.
    pub fn record_dialog_turn(&self, role: &str, content: &str, ts_unix: u64) -> Result<()> {
        if role != "user" && role != "assistant" {
            return Ok(());
        }
        let cleaned = content.trim();
        if cleaned.is_empty() {
            return Ok(());
        }
        let ts = ts_unix as i64;
        let conn = self.conn.lock().unwrap();
        let last: Option<(String, String, i64)> = conn
            .query_row(
                "SELECT role, content, created_at FROM dialog_turns ORDER BY created_at DESC, id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((prev_role, prev_content, prev_ts)) = last {
            if prev_role == role && prev_content == cleaned && (ts - prev_ts).abs() <= 5 {
                return Ok(());
            }
        }
        conn.execute(
            "INSERT INTO dialog_turns (role, content, created_at) VALUES (?1, ?2, ?3)",
            params![role, cleaned, ts],
        )?;
        Ok(())
    }

    /// Returns the most recent `limit` conversation turns in chronological order (oldest -> newest).
    pub fn recent_dialog_turns(&self, limit: usize) -> Result<Vec<DialogTurn>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, role, content, created_at
            FROM dialog_turns
            ORDER BY created_at DESC, id DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(DialogTurn {
                id: row.get(0)?,
                role: row.get(1)?,
                content: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        let mut turns: Vec<DialogTurn> = rows.flatten().collect();
        turns.reverse();
        Ok(turns)
    }

    pub fn dialog_turn_count(&self) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM dialog_turns", [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }
}

fn row_to_goal(row: &rusqlite::Row<'_>) -> rusqlite::Result<AutonomousGoal> {
    Ok(AutonomousGoal {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        motivation_source: row.get(3)?,
        status: row.get(4)?,
        progress: row.get(5)?,
        next_step: row.get(6)?,
        priority: row.get(7)?,
        outcome_reflection: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        completed_at: row.get(11)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realm_isolation_excludes_hypothetical_dreams_from_factual_recall() {
        let store = MemoryStore::open_in_memory().unwrap();
        store
            .upsert_semantic_fact_in_realm(
                "identity",
                "真实事实",
                "主人做冷冻电镜研究",
                0.95,
                None,
                REALM_REAL_EXPERIENCE,
            )
            .unwrap();
        store
            .upsert_semantic_fact_in_realm(
                "dream_insight",
                "梦里虚构情景",
                "梦里和主人坐潜艇去火星做冷冻电镜",
                0.95,
                None,
                REALM_HYPOTHETICAL_DREAM,
            )
            .unwrap();

        let factual = store.search_semantic_facts_salient("冷冻电镜", 5, true).unwrap();
        assert_eq!(factual.len(), 1);
        assert_eq!(factual[0].subject, "真实事实");
    }

    #[test]
    fn episodic_search_recalls_real_episodes_and_ignores_hypothetical_dreams() {
        let store = MemoryStore::open_in_memory().unwrap();
        store
            .record_episode_in_realm(
                "半夜一起调通了 Rust 异步死锁，主人夸我很聪明",
                "raw trace real",
                0.88,
                REALM_REAL_EXPERIENCE,
            )
            .unwrap();
        store
            .record_episode_in_realm(
                "梦里假想我们用 Rust 写了个太空望远镜",
                "raw trace dream",
                0.95,
                REALM_HYPOTHETICAL_DREAM,
            )
            .unwrap();

        let hits = store.search_episodic_memories("Rust 异步", 4, 0.75).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].episode.summary.contains("异步死锁"));
    }

    #[test]
    fn opinion_evolution_logs_shift_and_syncs_own_opinion_fact() {
        let store = MemoryStore::open_in_memory().unwrap();
        let (_, shifted1) = store
            .upsert_interest_or_value(
                "AI 桌宠人格",
                "self",
                "stance",
                "一开始觉得多迎合主人会更讨喜",
                0.4,
                0.7,
                None,
                None,
            )
            .unwrap();
        assert!(!shifted1);

        let (_, shifted2) = store
            .upsert_interest_or_value(
                "AI 桌宠人格",
                "self",
                "stance",
                "现在更认同保持独立观点和真诚反馈，不当应声虫",
                0.9,
                0.92,
                Some("和主人深入聊完独立人格后产生的新体会"),
                None,
            )
            .unwrap();
        assert!(shifted2);

        let shifts = store.recent_opinion_shifts(5).unwrap();
        assert_eq!(shifts.len(), 1);
        assert!(shifts[0].new_view.contains("独立观点"));

        let core = store.list_core_persona_facts(10).unwrap();
        assert!(core.iter().any(|f| f.category == "own_opinion"));
    }

    #[test]
    fn curiosity_visits_and_habituation_work() {
        let store = MemoryStore::open_in_memory().unwrap();
        store
            .upsert_interest_or_value("深海鲸歌", "self", "interest", "鲸鱼好浪漫", 0.9, 0.9, None, None)
            .unwrap();
        store
            .upsert_interest_or_value("星空与天文", "self", "interest", "黑洞好酷", 0.8, 0.9, None, None)
            .unwrap();
        for _ in 0..3 {
            store.log_curiosity_visit("深海鲸歌", "ocean").unwrap();
        }
        store.log_curiosity_visit("黑洞", "space").unwrap();
        let recent = store.recent_curiosity_visits(8).unwrap();
        assert_eq!(recent.len(), 4);
        assert_eq!(recent[0].1, "space");

        let n = store.habituate_self_interests(&["鲸"], 0.5, 0.3).unwrap();
        assert_eq!(n, 1);
        let ivs = store.list_interests_values(Some("self"), Some("interest"), 5).unwrap();
        let whale = ivs.iter().find(|i| i.topic == "深海鲸歌").unwrap();
        let stars = ivs.iter().find(|i| i.topic == "星空与天文").unwrap();
        assert!((whale.affinity - 0.45).abs() < 1e-6);
        assert!((stars.affinity - 0.8).abs() < 1e-6);
        // never drops below the floor
        for _ in 0..10 {
            store.habituate_self_interests(&["鲸"], 0.5, 0.3).unwrap();
        }
        let ivs = store.list_interests_values(Some("self"), Some("interest"), 5).unwrap();
        assert!(ivs.iter().find(|i| i.topic == "深海鲸歌").unwrap().affinity >= 0.3 - 1e-9);
    }

    #[test]
    fn autonomous_goals_and_five_model_kg_work() {
        let store = MemoryStore::open_in_memory().unwrap();
        let gid = store
            .upsert_autonomous_goal(
                "研究深海鲸歌与声学信号处理",
                "想知道海洋声学和显微图像降噪有没有共同数学直觉",
                "curiosity",
                "搜一篇鲸歌频谱分析科普",
                0.85,
            )
            .unwrap();
        assert!(!store.advance_autonomous_goal(&gid, 0.45, Some("做个笔记"), None).unwrap());
        assert!(store.advance_autonomous_goal(&gid, 0.60, None, Some("搞明白啦！")).unwrap());

        store
            .upsert_kg_entity("大肥鱼", "self", "self", "数字生命", 1.0)
            .unwrap();
        store
            .upsert_kg_entity("主人", "host", "user", "科研与开发", 1.0)
            .unwrap();
        store
            .upsert_kg_entity("rg", "cli_tool", "environment", "本机搜索工具", 0.9)
            .unwrap();
        store
            .upsert_kg_entity("深海鲸歌", "external_topic", "world", "海洋声学", 0.9)
            .unwrap();
        store
            .upsert_kg_entity("夜聊默契", "milestone", "relationship", "共同熬夜经历", 0.9)
            .unwrap();
        store
            .record_relationship_milestone("care_moment", "热可可暖心时刻", "经期收到热可可", 0.85, 0.05)
            .unwrap();

        let stats = store.kg_stats_five_models().unwrap();
        assert_eq!(stats.self_entities, 1);
        assert_eq!(stats.user_entities, 1);
        assert_eq!(stats.world_entities, 1);
        assert_eq!(stats.environment_entities, 1);
        assert_eq!(stats.relationship_entities, 1);
        assert_eq!(stats.milestone_count, 1);
    }

    #[test]
    fn dialog_turns_persist_chronologically_and_deduplicate_retries() {
        let store = MemoryStore::open_in_memory().unwrap();
        let t0 = 1_700_000_000;
        store
            .record_dialog_turn("assistant", "主人最近有没有什么纯粹图个开心的小爱好呀？", t0)
            .unwrap();
        // Immediate duplicate retry within 5s should be ignored
        store
            .record_dialog_turn("assistant", "主人最近有没有什么纯粹图个开心的小爱好呀？", t0 + 2)
            .unwrap();
        store
            .record_dialog_turn("user", "我把你造出来算不算？", t0 + 120)
            .unwrap();
        store
            .record_dialog_turn("assistant", "算啊，怎么不算！", t0 + 125)
            .unwrap();
        // Non-dialog roles are ignored
        store
            .record_dialog_turn("desktop", "[Terminal] cargo test", t0 + 130)
            .unwrap();

        assert_eq!(store.dialog_turn_count().unwrap(), 3);
        let turns = store.recent_dialog_turns(2).unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].role, "user");
        assert_eq!(turns[0].content, "我把你造出来算不算？");
        assert_eq!(turns[1].role, "assistant");
        assert_eq!(turns[1].content, "算啊，怎么不算！");
    }
}
