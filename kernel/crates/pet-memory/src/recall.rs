//! Associative recall: relates what is happening right now (the host's words, the recent conversation,
//! what the pet believes the host is doing on screen) to everything she has learned or seen before —
//! semantic facts, knowledge-graph entities and real episodes (including past screen observations).
//!
//! Every memory is scored against every cue part with the same measure, so facts, KG nodes and
//! episodes compete on one scale:
//! - term overlap (ASCII words + CJK bigrams) weighted by IDF over her whole memory, so words that
//!   appear everywhere ("主人", "the") count for little and specific words count for a lot;
//! - a small bonus from the local hashed embedding for fuzzy matches.
//!
//! The result is only a candidate list; whether a memory is actually relevant enough to bring up is
//! left to the language model that reads it.

use crate::embedder::{cosine_similarity, decode_vector_blob, embed_text};
use crate::life::REALM_HYPOTHETICAL_DREAM;
use crate::store::MemoryStore;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Marker the situation engine prefixes to episodes recorded from watching the host's screen.
pub const SCREEN_OBSERVATION_MARKER: &str = "[情景感知]";

/// One piece of "what is going on now" to relate memories to, with its relative importance.
#[derive(Clone, Debug)]
pub struct CuePart {
    pub text: String,
    pub weight: f64,
}

/// Retrieval tunables (the pet-brain runtime config file fills these in).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct RecallTuning {
    /// Most recent real episodes scanned (older ones are left out).
    pub episode_scan_limit: usize,
    /// Episodes newer than this are "happening now" and already in context, not memories.
    pub skip_recent_minutes: i64,
    /// Saturation constant for matched IDF mass: about the mass of two rare terms.
    pub overlap_saturation: f64,
    /// A memory must cover this much of a cue's IDF mass (or the whole cue, if shorter) to count fully;
    /// stops one stray bigram from matching a short question.
    pub coverage_mass: f64,
    /// Weight of the hashed-embedding similarity bonus.
    pub embedding_weight: f64,
    /// How much the non-best cue parts add on top of the best one.
    pub secondary_cue_share: f64,
    /// Half-life-ish decay (days) for the mild recency preference.
    pub recency_days: f64,
    /// KG edges attached to each recalled entity, for context.
    pub kg_edges_per_entity: usize,
    /// Two memories whose texts are this similar (embedding cosine) count as one.
    pub duplicate_similarity: f64,
}

impl Default for RecallTuning {
    fn default() -> Self {
        Self {
            episode_scan_limit: 800,
            skip_recent_minutes: 20,
            overlap_saturation: 9.0,
            coverage_mass: 14.0,
            embedding_weight: 0.35,
            secondary_cue_share: 0.25,
            recency_days: 30.0,
            kg_edges_per_entity: 2,
            duplicate_similarity: 0.82,
        }
    }
}

/// Where a recalled memory came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum RecallSource {
    /// A semantic fact, with its category.
    Fact(String),
    /// A knowledge-graph entity, with its entity type and source ring.
    KgEntity { entity_type: String, source_ring: String },
    /// Something she noticed on the host's screen.
    ScreenObservation,
    /// Any other real episode (her own activities, past conversations).
    Episode,
}

#[derive(Clone, Debug, Serialize)]
pub struct RecalledMemory {
    pub key: String,
    pub source: RecallSource,
    pub when_unix: i64,
    pub text: String,
    /// Related KG edges, rendered as `a —relation→ b`.
    pub links: Vec<String>,
    pub score: f64,
}

struct Doc {
    key: String,
    source: RecallSource,
    when_unix: i64,
    text: String,
    terms: HashSet<String>,
    vector: Vec<f32>,
}

impl MemoryStore {
    /// Scores her whole memory against the cue and returns every memory with a positive score,
    /// best first. `exclude_keys` drops memories the caller already shows elsewhere (e.g. core facts).
    pub fn associative_recall(
        &self,
        cue: &[CuePart],
        tuning: &RecallTuning,
        exclude_keys: &HashSet<String>,
        limit: usize,
    ) -> Result<Vec<RecalledMemory>> {
        let parts: Vec<(Vec<String>, Vec<f32>, f64)> = cue
            .iter()
            .filter(|p| p.weight > 0.0 && !p.text.trim().is_empty())
            .map(|p| {
                let mut t: Vec<String> = term_set(&p.text).into_iter().collect();
                t.sort();
                (t, embed_text(&p.text), p.weight)
            })
            .filter(|(t, _, _)| !t.is_empty())
            .collect();
        if parts.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        let now = chrono::Utc::now().timestamp();
        let docs = self.load_recall_corpus(tuning, now)?;
        if docs.is_empty() {
            return Ok(Vec::new());
        }

        // Document frequency of every cue term over the whole corpus.
        let n = docs.len() as f64;
        let mut df: HashMap<&str, usize> = HashMap::new();
        for (terms, _, _) in &parts {
            for t in terms {
                df.entry(t.as_str()).or_insert(0);
            }
        }
        for d in &docs {
            for (t, c) in df.iter_mut() {
                if d.terms.contains(*t) {
                    *c += 1;
                }
            }
        }
        let idf = |t: &str| -> f64 {
            let f = *df.get(t).unwrap_or(&0) as f64;
            ((n + 1.0) / (f + 0.5)).ln().max(0.0)
        };
        let avg_len = docs.iter().map(|d| d.terms.len()).sum::<usize>() as f64 / n;

        let mut scored: Vec<(f64, &Doc)> = Vec::new();
        for d in &docs {
            if exclude_keys.contains(&d.key) {
                continue;
            }
            // Mild BM25-style length normalisation: long pages match more words by chance.
            let len_norm = (d.terms.len() as f64 / avg_len.max(1.0)).powf(0.25).clamp(0.85, 1.4);
            let mut per_part: Vec<f64> = Vec::with_capacity(parts.len());
            for (terms, vec, w) in &parts {
                let mass: f64 = terms.iter().filter(|t| d.terms.contains(*t)).map(|t| idf(t)).sum();
                if mass <= 0.0 {
                    per_part.push(0.0);
                    continue;
                }
                let total: f64 = terms.iter().map(|t| idf(t)).sum();
                let coverage = (mass / total.min(tuning.coverage_mass).max(1e-6)).min(1.0).sqrt();
                let overlap = (1.0 - (-(mass / len_norm) / tuning.overlap_saturation).exp()) * coverage;
                let cos = cosine_similarity(vec, &d.vector) as f64;
                let bonus = tuning.embedding_weight * (cos - 0.1).max(0.0);
                per_part.push(w * (overlap + bonus));
            }
            let best = per_part.iter().cloned().fold(0.0_f64, f64::max);
            if best <= 0.0 {
                continue;
            }
            let rest: f64 = per_part.iter().sum::<f64>() - best;
            let age_days = ((now - d.when_unix).max(0) as f64) / 86_400.0;
            let recency = 0.85 + 0.15 * (-age_days / tuning.recency_days.max(1.0)).exp();
            scored.push(((best + tuning.secondary_cue_share * rest) * recency, d));
        }
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        // Keep the best of near-duplicates (a surf note is stored as a fact, a KG node and an episode).
        let mut kept: Vec<(f64, &Doc)> = Vec::new();
        for (s, d) in scored {
            if kept.len() >= limit {
                break;
            }
            let dup = kept
                .iter()
                .any(|(_, k)| cosine_similarity(&k.vector, &d.vector) as f64 >= tuning.duplicate_similarity);
            if !dup {
                kept.push((s, d));
            }
        }

        let mut out = Vec::with_capacity(kept.len());
        for (score, d) in kept {
            let links = match &d.source {
                RecallSource::KgEntity { .. } if tuning.kg_edges_per_entity > 0 => {
                    let name = d.key.trim_start_matches("kg:");
                    self.kg_edges_touching(name, tuning.kg_edges_per_entity)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|e| format!("{} —{}→ {}", e.src_name, e.relation, e.dst_name))
                        .collect()
                }
                _ => Vec::new(),
            };
            out.push(RecalledMemory {
                key: d.key.clone(),
                source: d.source.clone(),
                when_unix: d.when_unix,
                text: d.text.clone(),
                links,
                score,
            });
        }
        Ok(out)
    }

    fn load_recall_corpus(&self, tuning: &RecallTuning, now: i64) -> Result<Vec<Doc>> {
        let conn = self.conn.lock().unwrap();
        let mut docs = Vec::new();

        // Semantic facts (never hypothetical dream content).
        {
            let mut stmt = conn.prepare(
                r#"
                SELECT f.id, f.category, f.subject, f.content, f.updated_at, v.vector_blob
                FROM semantic_facts f
                LEFT JOIN semantic_fact_vectors v ON v.fact_id = f.id
                WHERE COALESCE(f.memory_realm, 'real_experience') != ?1
                "#,
            )?;
            let rows = stmt.query_map([REALM_HYPOTHETICAL_DREAM], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<Vec<u8>>>(5)?,
                ))
            })?;
            for (id, category, subject, content, ts, blob) in rows.flatten() {
                let text = format!("{subject}：{content}");
                let vector = blob.map(|b| decode_vector_blob(&b)).unwrap_or_else(|| embed_text(&text));
                docs.push(Doc {
                    key: id,
                    source: RecallSource::Fact(category),
                    when_unix: ts,
                    terms: term_set(&text),
                    text,
                    vector,
                });
            }
        }

        // Knowledge-graph entities.
        {
            let mut stmt =
                conn.prepare("SELECT name, entity_type, source_ring, summary, updated_at FROM kg_entities")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?;
            for (name, entity_type, source_ring, summary, ts) in rows.flatten() {
                let text = if summary.trim().is_empty() { name.clone() } else { format!("{name}：{summary}") };
                docs.push(Doc {
                    key: format!("kg:{name}"),
                    source: RecallSource::KgEntity { entity_type, source_ring },
                    when_unix: ts,
                    terms: term_set(&text),
                    vector: embed_text(&text),
                    text,
                });
            }
        }

        // Real episodes, newest first, minus the ones that are still "now".
        {
            let cutoff = now - tuning.skip_recent_minutes.max(0) * 60;
            let mut stmt = conn.prepare(
                r#"
                SELECT e.id, e.started_at, e.summary, v.vector_blob
                FROM episodic_memories e
                LEFT JOIN episodic_memory_vectors v ON v.episode_id = e.id
                WHERE COALESCE(e.memory_realm, 'real_experience') = 'real_experience'
                  AND e.started_at < ?1
                ORDER BY e.started_at DESC
                LIMIT ?2
                "#,
            )?;
            let rows = stmt.query_map(rusqlite::params![cutoff, tuning.episode_scan_limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<Vec<u8>>>(3)?,
                ))
            })?;
            for (id, ts, summary, blob) in rows.flatten() {
                let source = if summary.trim_start().starts_with(SCREEN_OBSERVATION_MARKER) {
                    RecallSource::ScreenObservation
                } else {
                    RecallSource::Episode
                };
                let text = summary.trim_start().trim_start_matches(SCREEN_OBSERVATION_MARKER).trim().to_string();
                let vector = blob.map(|b| decode_vector_blob(&b)).unwrap_or_else(|| embed_text(&text));
                docs.push(Doc { key: id, source, when_unix: ts, terms: term_set(&text), text, vector });
            }
        }
        Ok(docs)
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

fn segmenter() -> &'static jieba_rs::Jieba {
    static JIEBA: OnceLock<jieba_rs::Jieba> = OnceLock::new();
    JIEBA.get_or_init(jieba_rs::Jieba::new)
}

/// Index terms of a text: ASCII/alphanumeric words (2+ chars) and Chinese words from jieba
/// segmentation (2+ chars). Longer Chinese words also contribute their character bigrams, so
/// "冷冻电镜" still meets "电镜" when the two texts were segmented differently.
pub fn term_set(text: &str) -> HashSet<String> {
    let lower = text.to_lowercase();
    let mut out = HashSet::new();
    for tok in lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if tok.len() >= 2 && !tok.chars().all(|c| c.is_ascii_digit()) {
            out.insert(tok.to_string());
        }
    }
    for token in segmenter().cut(&lower, true) {
        let word = token.word;
        let chars: Vec<char> = word.chars().collect();
        if chars.len() < 2 || !chars.iter().all(|c| is_cjk(*c)) {
            continue;
        }
        out.insert(word.to_string());
        if chars.len() >= 3 {
            for w in chars.windows(2) {
                out.insert(w.iter().collect());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(text: &str) -> Vec<CuePart> {
        vec![CuePart { text: text.to_string(), weight: 1.0 }]
    }

    #[test]
    fn specific_overlap_beats_generic_words() {
        let store = MemoryStore::open_in_memory().unwrap();
        store
            .upsert_semantic_fact("personal_interest", "鸟类迁徙", "候鸟靠地磁场和星空导航，北极燕鸥每年往返两极", 0.85, None)
            .unwrap();
        for i in 0..12 {
            store
                .upsert_semantic_fact("own_opinion", &format!("随想{i}"), "主人今天好像很忙，我在旁边安静待着", 0.8, None)
                .unwrap();
        }
        let hits = store
            .associative_recall(&cue("主人在查候鸟怎么导航的"), &RecallTuning::default(), &HashSet::new(), 5)
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits[0].text.contains("候鸟"), "got {:?}", hits[0].text);
    }

    #[test]
    fn kg_entities_and_screen_observations_are_recalled_with_their_source() {
        let store = MemoryStore::open_in_memory().unwrap();
        store.upsert_kg_entity("tokio", "external_topic", "external_web", "Rust 异步运行时，select! 宏会取消未完成的分支", 0.9).unwrap();
        store.upsert_kg_edge("大肥鱼", "explored_independently", "tokio", "external_web", 0.9, "surf").unwrap();
        let old = chrono::Utc::now().timestamp() - 3 * 86_400;
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO episodic_memories (id, started_at, summary, emotional_valence, consolidated) VALUES ('e1', ?1, ?2, 0.25, 0)",
                rusqlite::params![old, "[情景感知] 观察到主人当前在做：调试 tokio select 取消问题；卡点：任务被意外取消"],
            )
            .unwrap();
        }
        let hits = store
            .associative_recall(&cue("tokio select 又把我的任务取消了"), &RecallTuning::default(), &HashSet::new(), 5)
            .unwrap();
        let kg = hits.iter().find(|h| matches!(h.source, RecallSource::KgEntity { .. })).expect("kg hit");
        assert!(kg.links.iter().any(|l| l.contains("explored_independently")));
        let obs = hits.iter().find(|h| h.source == RecallSource::ScreenObservation).expect("observation hit");
        assert!(!obs.text.starts_with(SCREEN_OBSERVATION_MARKER));
    }

    #[test]
    fn nothing_related_means_nothing_recalled() {
        let store = MemoryStore::open_in_memory().unwrap();
        store.upsert_semantic_fact("personal_interest", "鸟类迁徙", "候鸟靠地磁场导航", 0.85, None).unwrap();
        let hits = store
            .associative_recall(&cue("帮我订一张去上海的高铁票"), &RecallTuning::default(), &HashSet::new(), 5)
            .unwrap();
        assert!(hits.is_empty(), "unexpected {hits:?}");
    }

    #[test]
    fn recent_episodes_and_excluded_keys_are_skipped() {
        let store = MemoryStore::open_in_memory().unwrap();
        store.record_episode("刚刚和主人聊了冷冻电镜重构", "", 0.6).unwrap();
        let id = store.upsert_semantic_fact("project", "冷冻电镜", "主人在做冷冻电镜三维重构", 0.9, None).unwrap();
        let mut ex = HashSet::new();
        ex.insert(id);
        let hits = store.associative_recall(&cue("冷冻电镜重构"), &RecallTuning::default(), &ex, 5).unwrap();
        assert!(hits.is_empty(), "unexpected {hits:?}");
    }
}
