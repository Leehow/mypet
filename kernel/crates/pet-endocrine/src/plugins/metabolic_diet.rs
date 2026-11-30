use pet_spine::{GlandPlugin, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};

/// Tracks pharmacokinetics (half-life decay & rebound) of fed consumables:
/// - `americano_coffee` / `coffee`: suppresses sleep_drive up to 40% for ~2h, then triggers adenosine rebound
/// - `hot_cocoa` / `heat_patch`: soothes menstrual/overtime irritability and eases pain somatic tags
/// - `snack`: modest comfort & energy lift
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MetabolicDietPlugin {
    /// Remaining caffeine level (0.0 ..= 1.5)
    pub caffeine_level: f32,
    /// Accumulated post-caffeine adenosine rebound debt
    pub caffeine_rebound: f32,
    /// Soothing warmth level from hot cocoa / heat patch (0.0 ..= 1.5)
    pub comfort_warmth: f32,
    /// Pending ATP snack top-up to apply smoothly
    pub sugar_boost: f32,
}

impl MetabolicDietPlugin {
    pub fn ingest(&mut self, item_id: &str) {
        match item_id {
            "americano_coffee" | "coffee" | "espresso" => {
                self.caffeine_level = (self.caffeine_level + 1.0).min(1.5);
                self.caffeine_rebound = (self.caffeine_rebound + 0.25).min(0.6);
            }
            "hot_cocoa" | "cocoa" | "warm_tea" => {
                self.comfort_warmth = (self.comfort_warmth + 0.9).min(1.5);
                self.sugar_boost = (self.sugar_boost + 8.0).min(20.0);
            }
            "heat_patch" | "warm_pack" => {
                self.comfort_warmth = (self.comfort_warmth + 1.2).min(1.5);
            }
            "white_rice" | "rice" => {
                self.sugar_boost = (self.sugar_boost + 24.0).min(30.0);
                self.comfort_warmth = (self.comfort_warmth + 0.75).min(1.5);
            }
            "snack" | "cookie" | "dessert" => {
                self.sugar_boost = (self.sugar_boost + 14.0).min(25.0);
                self.comfort_warmth = (self.comfort_warmth + 0.35).min(1.5);
            }
            _ => {
                self.comfort_warmth = (self.comfort_warmth + 0.25).min(1.5);
            }
        }
    }
}

impl GlandPlugin for MetabolicDietPlugin {
    fn id(&self) -> &'static str {
        "metabolic_diet"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            if let OrganismEvent::ConsumableFed { item_id } = ev {
                self.ingest(item_id);
            }
        }

        // Caffeine half-life ~ 7200s (2 hours)
        let caf_decay = (-dt_secs * (2.0_f32.ln() / 7200.0)).exp();
        self.caffeine_level *= caf_decay;
        if self.caffeine_level < 0.01 {
            self.caffeine_level = 0.0;
        }
        // Rebound slowly clears once caffeine has worn off
        if self.caffeine_level < 0.25 && self.caffeine_rebound > 0.0 {
            self.caffeine_rebound = (self.caffeine_rebound - 0.00012 * dt_secs).max(0.0);
        }

        // Comfort warmth half-life ~ 3600s (1 hour)
        let warm_decay = (-dt_secs * (2.0_f32.ln() / 3600.0)).exp();
        self.comfort_warmth *= warm_decay;
        if self.comfort_warmth < 0.01 {
            self.comfort_warmth = 0.0;
        }

        // Sugar boost decays quickly as it gets absorbed
        self.sugar_boost = (self.sugar_boost - 0.05 * dt_secs).max(0.0);
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        if self.caffeine_level > 0.15 {
            // Suppresses sleep_drive up to 40%
            let suppression = (self.caffeine_level.min(1.0) * 0.40).clamp(0.0, 0.40);
            snapshot.sleep_drive = (snapshot.sleep_drive * (1.0 - suppression)).clamp(0.0, 1.0);
            snapshot.somatic_tags.push("咖啡因提神中".to_string());
        } else if self.caffeine_rebound > 0.05 {
            // Adenosine rebound after caffeine wears off
            snapshot.sleep_drive = (snapshot.sleep_drive + self.caffeine_rebound * 0.35).clamp(0.0, 1.0);
            snapshot.somatic_tags.push("咖啡药效退去犯困反跳".to_string());
        }

        if self.comfort_warmth > 0.15 {
            let soothe = (self.comfort_warmth.min(1.0) * 0.45).clamp(0.0, 0.45);
            snapshot.irritability = (snapshot.irritability - soothe).clamp(0.0, 1.0);
            snapshot.cortisol_stress = (snapshot.cortisol_stress - soothe * 0.5).clamp(0.0, 1.0);
            // Soften pain tags when comforted with hot cocoa / heat patch
            snapshot.somatic_tags.retain(|t| t != "小腹坠胀微倦");
            snapshot.somatic_tags.push("暖呼呼被安抚了".to_string());
        }

        if self.sugar_boost > 0.5 {
            snapshot.stamina = (snapshot.stamina + self.sugar_boost * 0.5).min(snapshot.stamina_cap);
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
