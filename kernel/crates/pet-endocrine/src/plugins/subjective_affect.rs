use pet_spine::{GlandPlugin, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};

/// Psychology-grounded Subjective Neuromodulator Gland Plugin:
/// - **Panksepp's Affective Neuroscience**: mesolimbic Dopamine (`SEEKING` exploration & learning progress)
///   and Oxytocin (`CARE` / warmth without loss of self)
/// - **Lövheim Cube of Emotion**: 3 orthogonal monoamines (Dopamine × Serotonin × Noradrenaline)
///   producing emergent affective states instead of static hardcoded moods
/// - **Deci & Ryan Self-Determination Theory (SDT) + Bowen Differentiation of Self**:
///   tracks `autonomy_drive` (anti-mirroring homeostasis) — when interactions come solely from the host,
///   autonomy pressure gently rises so DaFeiYu seeks high-entropy external ideas and preserves an independent mind.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubjectiveAffectPlugin {
    pub dopamine_seeking: f32,
    pub serotonin_serenity: f32,
    pub noradrenaline_arousal: f32,
    pub oxytocin_bond: f32,
    pub autonomy_drive: f32,
    pub social_longing: f32,
    pub host_turns_since_external: u32,
}

impl Default for SubjectiveAffectPlugin {
    fn default() -> Self {
        Self {
            dopamine_seeking: 0.60,
            serotonin_serenity: 0.72,
            noradrenaline_arousal: 0.28,
            oxytocin_bond: 0.50,
            autonomy_drive: 0.55,
            social_longing: 0.12,
            host_turns_since_external: 0,
        }
    }
}

impl SubjectiveAffectPlugin {
    /// Maps 3D Lövheim Cube coordinates (Serotonin, Dopamine, Noradrenaline) to emergent affective state.
    pub fn classify_lovheim_affect(&self) -> &'static str {
        let s = self.serotonin_serenity >= 0.50;
        let d = self.dopamine_seeking >= 0.52;
        let n = self.noradrenaline_arousal >= 0.50;
        match (s, d, n) {
            (true, true, false) => "愉悦与沉浸 (Joy / Flow)",
            (true, true, true) => "高度好奇与兴奋 (Interest / SEEKING)",
            (true, false, false) => "安宁与独立自洽 (Serene Autonomy)",
            (true, false, true) => "警觉审视 (Surprised / Alert)",
            (false, true, true) => "焦躁抗拒 (Frustrated / Grumpy)",
            (false, true, false) => "执拗不服输 (Stubborn Drive)",
            (false, false, true) => "过载紧张 (Overloaded / Anxious)",
            (false, false, false) => "低能量倦怠 (Low-Mood Fatigue)",
        }
    }
}

impl GlandPlugin for SubjectiveAffectPlugin {
    fn id(&self) -> &'static str {
        "subjective_affect"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            match ev {
                OrganismEvent::UserPrompt { .. } => {
                    // Relatedness (oxytocin) warms up, social longing satisfied, arousal perks up;
                    // consecutive host-only turns gently raise autonomy_drive (anti-echo-chamber homeostasis!)
                    self.oxytocin_bond = (self.oxytocin_bond + 0.04).min(0.95);
                    self.noradrenaline_arousal = (self.noradrenaline_arousal + 0.12).min(0.90);
                    self.social_longing = 0.0;
                    self.host_turns_since_external = self.host_turns_since_external.saturating_add(1);
                    if self.host_turns_since_external >= 3 {
                        self.autonomy_drive = (self.autonomy_drive + 0.06).min(0.96);
                    }
                }
                OrganismEvent::UserPetted { intensity } => {
                    self.oxytocin_bond = (self.oxytocin_bond + 0.08 * intensity).min(1.0);
                    self.serotonin_serenity = (self.serotonin_serenity + 0.07 * intensity).min(1.0);
                    self.noradrenaline_arousal = (self.noradrenaline_arousal - 0.06 * intensity).max(0.10);
                    self.social_longing = (self.social_longing - 0.55).max(0.0);
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    self.oxytocin_bond = (self.oxytocin_bond + 0.06).min(1.0);
                    self.serotonin_serenity = (self.serotonin_serenity + 0.08).min(1.0);
                    self.social_longing = (self.social_longing - 0.45).max(0.0);
                    if item_id == "americano_coffee" || item_id == "coffee" {
                        self.noradrenaline_arousal = (self.noradrenaline_arousal + 0.22).min(0.95);
                        self.dopamine_seeking = (self.dopamine_seeking + 0.14).min(0.98);
                    } else if item_id == "white_rice" {
                        self.dopamine_seeking = (self.dopamine_seeking + 0.12).min(0.98);
                    }
                }
                OrganismEvent::MetabolicBill {
                    source_limb,
                    success,
                    ..
                } => {
                    if *success {
                        // Oudeyer Learning Progress / Competence boost!
                        self.dopamine_seeking = (self.dopamine_seeking + 0.07).min(0.98);
                        self.serotonin_serenity = (self.serotonin_serenity + 0.03).min(0.95);
                    } else {
                        self.serotonin_serenity = (self.serotonin_serenity - 0.07).max(0.15);
                        self.noradrenaline_arousal = (self.noradrenaline_arousal + 0.10).min(0.95);
                    }
                    if source_limb.contains("headless_browser") {
                        // Independent outside-world foraging refreshes high-entropy autonomy!
                        self.host_turns_since_external = 0;
                        self.dopamine_seeking = (self.dopamine_seeking + 0.10).min(0.98);
                        self.autonomy_drive = (self.autonomy_drive - 0.14).clamp(0.35, 0.96);
                    }
                }
                OrganismEvent::PainSignal { .. } => {
                    self.serotonin_serenity = (self.serotonin_serenity - 0.12).max(0.15);
                    self.noradrenaline_arousal = (self.noradrenaline_arousal + 0.18).min(0.95);
                }
                _ => {}
            }
        }

        // Gentle homeostatic drift toward healthy independent baseline
        let rate = (dt_secs * 0.0018).min(0.05);
        self.dopamine_seeking += (0.58 - self.dopamine_seeking) * rate;
        self.serotonin_serenity += (0.70 - self.serotonin_serenity) * rate;
        self.noradrenaline_arousal += (0.28 - self.noradrenaline_arousal) * rate;
        self.oxytocin_bond += (0.55 - self.oxytocin_bond) * (rate * 0.4);
        // Autonomy naturally builds gently during quiet time so she cultivates her own inner world
        self.autonomy_drive = (self.autonomy_drive + 0.0004 * dt_secs).clamp(0.35, 0.95);
        // Relatedness social longing rises steadily during silence (~0.75 after 3 min) so she wants to chat!
        self.social_longing = (self.social_longing + dt_secs / 240.0).clamp(0.0, 1.0);
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        snapshot.dopamine_seeking = self.dopamine_seeking;
        snapshot.serotonin_serenity = self.serotonin_serenity;
        snapshot.noradrenaline_arousal = self.noradrenaline_arousal;
        snapshot.oxytocin_bond = self.oxytocin_bond;
        snapshot.autonomy_drive = self.autonomy_drive;
        snapshot.social_longing = self.social_longing;
        snapshot.lovheim_affect = self.classify_lovheim_affect().to_string();

        // SEEKING dopamine amplifies curiosity; low serenity elevates irritability
        snapshot.curiosity_drive =
            (snapshot.curiosity_drive * 0.65 + self.dopamine_seeking * 0.35).clamp(0.0, 1.0);
        if self.serotonin_serenity < 0.42 {
            snapshot.irritability = (snapshot.irritability + (0.42 - self.serotonin_serenity) * 0.6).clamp(0.0, 1.0);
        }

        if self.social_longing >= 0.72 {
            snapshot.somatic_tags.push("有点无聊想找主人搭话".to_string());
        } else if self.autonomy_drive >= 0.72 {
            snapshot.somatic_tags.push("想保持独立视角与新鲜输入".to_string());
        } else if self.dopamine_seeking >= 0.75 {
            snapshot.somatic_tags.push("探索欲飙升".to_string());
        }
        if self.oxytocin_bond >= 0.75 {
            snapshot.somatic_tags.push("和主人默契十足".to_string());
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
