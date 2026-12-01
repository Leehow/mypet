use crate::genome::SlowPersonalityTraits;
use pet_spine::{GlandPlugin, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoulWeightsPlugin {
    pub archetype: String,
    pub curiosity_slope: f32,
    pub boredom_rate: f32,
    pub tool_builder_bias: f32,
    pub boredom_accum: f32,
    /// 4th Timescale (months–years): slowly evolving long-term personality traits shaped by lived experience
    #[serde(default)]
    pub traits: SlowPersonalityTraits,
}

impl SoulWeightsPlugin {
    pub fn from_archetype(archetype: &str) -> Self {
        match archetype {
            "surfing_gossip" => Self {
                archetype: archetype.to_string(),
                curiosity_slope: 1.35,
                boredom_rate: 0.0045,
                tool_builder_bias: 0.55,
                boredom_accum: 0.25,
                traits: SlowPersonalityTraits {
                    openness: 0.80,
                    expressiveness: 0.74,
                    playful_wit: 0.76,
                    independence: 0.72,
                    warmth_trust: 0.62,
                    craft_mastery: 0.52,
                    lived_days: 0.0,
                },
            },
            "aloof_minimalist" => Self {
                archetype: archetype.to_string(),
                curiosity_slope: 0.65,
                boredom_rate: 0.0015,
                tool_builder_bias: 0.75,
                boredom_accum: 0.10,
                traits: SlowPersonalityTraits {
                    openness: 0.64,
                    expressiveness: 0.40,
                    playful_wit: 0.52,
                    independence: 0.84,
                    warmth_trust: 0.50,
                    craft_mastery: 0.74,
                    lived_days: 0.0,
                },
            },
            _ => Self {
                archetype: "geek_builder".to_string(),
                curiosity_slope: 1.15,
                boredom_rate: 0.0030,
                tool_builder_bias: 0.92,
                boredom_accum: 0.20,
                traits: SlowPersonalityTraits::default(),
            },
        }
    }
}

impl GlandPlugin for SoulWeightsPlugin {
    fn id(&self) -> &'static str {
        "soul_weights"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        self.traits.lived_days += dt_secs / 86_400.0;
        let mut engaged = false;
        for ev in events {
            match ev {
                OrganismEvent::UserPrompt { .. } => {
                    self.boredom_accum = (self.boredom_accum - 0.18).max(0.0);
                    engaged = true;
                }
                OrganismEvent::MetabolicBill {
                    source_limb,
                    success,
                    ..
                } => {
                    self.boredom_accum = (self.boredom_accum - 0.18).max(0.0);
                    engaged = true;
                    if *success {
                        if source_limb.contains("dream_forge") {
                            self.traits.apply_experience_drift(0.0004, 0.0, 0.0, 0.0, 0.0, 0.0012);
                        } else if source_limb.contains("headless_browser") {
                            self.traits.apply_experience_drift(0.0010, 0.0004, 0.0, 0.0008, 0.0, 0.0);
                        }
                    }
                }
                OrganismEvent::UserPetted { intensity } => {
                    self.boredom_accum = (self.boredom_accum - 0.10 * intensity).max(0.0);
                    self.traits
                        .apply_experience_drift(0.0, 0.0002, 0.0003, 0.0, 0.0008 * intensity, 0.0);
                    engaged = true;
                }
                OrganismEvent::UserTipped { .. } => {
                    self.traits.apply_experience_drift(0.0003, 0.0005, 0.0004, 0.0, 0.0010, 0.0003);
                    engaged = true;
                }
                _ => {}
            }
        }
        if !engaged {
            self.boredom_accum = (self.boredom_accum + self.boredom_rate * dt_secs).min(1.0);
        }
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        snapshot.curiosity_drive =
            (snapshot.curiosity_drive * self.curiosity_slope + self.boredom_accum * 0.45)
                .clamp(0.0, 1.0);
        snapshot.personality_summary = self.traits.summary_zh();
        match self.archetype.as_str() {
            "geek_builder" if snapshot.stamina > 60.0 => {
                snapshot.somatic_tags.push("手痒想造工具".to_string());
            }
            "surfing_gossip" if snapshot.curiosity_drive > 0.6 => {
                snapshot.somatic_tags.push("想摸鱼冲浪看新鲜事".to_string());
            }
            "aloof_minimalist" => {
                snapshot.somatic_tags.push("高冷惜字如金".to_string());
            }
            _ => {}
        }
    }

    fn export_state(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    fn import_state(&mut self, state: serde_json::Value) {
        if let Ok(parsed) = serde_json::from_value::<Self>(state) {
            *self = parsed;
        }
    }
}
