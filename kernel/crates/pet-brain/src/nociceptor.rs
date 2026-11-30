use pet_memory::{MemoryMissDiagnosis, MemoryStore};
use pet_spine::{ModulatorSnapshot, NeuralBus, OrganismEvent, PainKind};

const CORRECTION_TRIGGERS: &[&str] = &[
    "我之前说过",
    "怎么又忘了",
    "上次告诉过你",
    "你忘了",
    "又做错了",
    "you forgot",
    "i told you before",
    "why did you forget",
];

/// Metacognitive Nociceptor (Section 6.2):
/// Detects digital pain from host amnesia corrections, excessive stamina burn/retries,
/// and nightly chronic error audits, dispatching `PainSignal` onto the Neural Bus.
pub struct MetacognitiveNociceptor {
    memory: MemoryStore,
    bus: NeuralBus,
}

impl MetacognitiveNociceptor {
    pub fn new(memory: MemoryStore, bus: NeuralBus) -> Self {
        Self { memory, bus }
    }

    /// Inspects user prompt for amnesia/correction signals and performs full SQLite triage.
    pub fn inspect_user_correction(&self, prompt: &str) -> Option<PainKind> {
        let lower = prompt.to_lowercase();
        let triggered = CORRECTION_TRIGGERS
            .iter()
            .any(|p| lower.contains(&p.to_lowercase()));
        if !triggered {
            return None;
        }

        // Extract candidate keyword by removing trigger phrases
        let mut topic = prompt.to_string();
        for t in CORRECTION_TRIGGERS {
            topic = topic.replace(t, " ");
        }
        let topic = topic.trim();
        let query = if topic.is_empty() { prompt } else { topic };

        match self.memory.diagnose_memory_miss(query) {
            Ok(MemoryMissDiagnosis::NotIngested) => {
                self.bus.publish(OrganismEvent::PainSignal {
                    kind: PainKind::MemoryMiss,
                    target_crate: "pet-memory".to_string(),
                    context_dump: format!(
                        "Host correction `{prompt}` -> keyword `{query}` NOT FOUND in semantic_facts (NREM distillation missed ingestion)."
                    ),
                });
                Some(PainKind::MemoryMiss)
            }
            Ok(MemoryMissDiagnosis::RecallRankingMiss { matching_fact_ids }) => {
                self.bus.publish(OrganismEvent::PainSignal {
                    kind: PainKind::MemoryRecallRanking,
                    target_crate: "pet-memory".to_string(),
                    context_dump: format!(
                        "Host correction `{prompt}` -> keyword `{query}` EXISTS in DB ({matching_fact_ids:?}) but missed top-5 RRF recall!"
                    ),
                });
                Some(PainKind::MemoryRecallRanking)
            }
            _ => None,
        }
    }

    /// Detects high-cost metabolic inefficiency (>5 retries or >40% stamina_cap burned on one task).
    pub fn inspect_task_efficiency(
        &self,
        task_summary: &str,
        retries: usize,
        stamina_burned: f32,
        snapshot: &ModulatorSnapshot,
    ) -> bool {
        let ratio = stamina_burned / snapshot.stamina_cap.max(1.0);
        if retries > 5 || ratio > 0.40 {
            self.bus.publish(OrganismEvent::PainSignal {
                kind: PainKind::MetabolicInefficiency,
                target_crate: "pet-brain".to_string(),
                context_dump: format!(
                    "Task `{task_summary}` inefficient: retries={retries}, stamina_burned={stamina_burned:.1}/{:.1} ({:.0}%)",
                    snapshot.stamina_cap,
                    ratio * 100.0
                ),
            });
            return true;
        }
        false
    }

    /// Nightly NREM chronic audit of tool failure rate.
    pub fn audit_chronic_health(&self) -> Option<String> {
        if let Ok((calls, successes)) = self.memory.chronic_tool_error_rate() {
            if calls >= 10 {
                let err_rate = 1.0 - (successes as f64 / calls as f64);
                if err_rate > 0.25 {
                    let msg = format!(
                        "Chronic tool error rate {:.1}% ({successes}/{calls} succeeded); scheduling pet-limbs audit",
                        err_rate * 100.0
                    );
                    self.bus.publish(OrganismEvent::PainSignal {
                        kind: PainKind::ToolErrorSpike,
                        target_crate: "pet-limbs".to_string(),
                        context_dump: msg.clone(),
                    });
                    return Some(msg);
                }
            }
        }
        None
    }
}
