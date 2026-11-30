use pet_spine::{CommandAction, GlandPlugin, HormoneCycleConfig, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Models a continuous dual-hormone (estrogen + progesterone) physiological cycle:
/// Menstrual (days 1..=5) -> Follicular (days 6..=12) -> Ovulatory (days 13..=16) -> Luteal/PMS (days 17..=28).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HormoneCyclePlugin {
    pub enabled: bool,
    pub cycle_length_days: u32,
    /// Floating-point day in [0.0, cycle_length_days)
    pub cycle_day: f32,
}

impl HormoneCyclePlugin {
    pub fn from_config(cfg: &HormoneCycleConfig) -> Self {
        let len = cfg.cycle_length_days.max(21);
        let init = cfg.initial_day.saturating_sub(1) % len;
        Self {
            enabled: cfg.enabled,
            cycle_length_days: len,
            cycle_day: init as f32,
        }
    }

    pub fn phase_name(&self) -> &'static str {
        let frac = self.cycle_day / self.cycle_length_days.max(1) as f32;
        if frac < 0.18 {
            "menstrual"
        } else if frac < 0.44 {
            "follicular"
        } else if frac < 0.58 {
            "ovulatory"
        } else {
            "luteal"
        }
    }

    /// Returns (stamina_cap_multiplier, irritability_delta, curiosity_multiplier)
    pub fn hormone_curve(&self) -> (f32, f32, f32) {
        let frac = (self.cycle_day / self.cycle_length_days.max(1) as f32).clamp(0.0, 1.0);
        // Smooth continuous estrogen peak around ovulation (frac ~ 0.50)
        let ovulation_bump = (-(frac - 0.50).powi(2) / 0.008).exp();
        // Menstrual dip (frac ~ 0.0..0.18: -20% to -25% stamina_cap) and late-luteal PMS dip (frac ~ 0.85..1.0)
        let menstrual_dip = if frac < 0.18 {
            0.85 + 0.15 * (PI * (frac / 0.18)).sin()
        } else if frac > 0.85 {
            ((frac - 0.85) / 0.15) * 0.85
        } else {
            0.0
        };

        let stamina_mult = (1.0 + 0.15 * ovulation_bump - 0.24 * menstrual_dip).clamp(0.75, 1.15);
        let irritability_delta = (0.28 * menstrual_dip - 0.05 * ovulation_bump).clamp(-0.05, 0.35);
        let curiosity_mult = (1.0 + 0.22 * ovulation_bump - 0.30 * menstrual_dip).clamp(0.65, 1.25);
        (stamina_mult, irritability_delta, curiosity_mult)
    }
}

impl GlandPlugin for HormoneCyclePlugin {
    fn id(&self) -> &'static str {
        "hormone_cycle"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            if let OrganismEvent::Command(CommandAction::SetHormoneDay { day }) = ev {
                let len = self.cycle_length_days.max(1);
                self.cycle_day = (day.saturating_sub(1) % len) as f32;
            }
        }
        if !self.enabled {
            return;
        }
        // Advance cycle day by real wall-clock seconds
        let delta_days = dt_secs / 86_400.0;
        self.cycle_day = (self.cycle_day + delta_days) % (self.cycle_length_days.max(1) as f32);
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        if !self.enabled {
            snapshot.hormone_phase = "disabled".to_string();
            return;
        }

        let phase = self.phase_name();
        snapshot.hormone_phase = phase.to_string();

        let (stamina_mult, irrit_delta, curiosity_mult) = self.hormone_curve();
        snapshot.stamina_cap = (snapshot.stamina_cap * stamina_mult).clamp(60.0, 125.0);
        if snapshot.stamina > snapshot.stamina_cap {
            snapshot.stamina = snapshot.stamina_cap;
        }
        snapshot.irritability = (snapshot.irritability + irrit_delta).clamp(0.0, 1.0);
        snapshot.curiosity_drive = (snapshot.curiosity_drive * curiosity_mult).clamp(0.0, 1.0);

        match phase {
            "ovulatory" => {
                snapshot.somatic_tags.push("状态极佳充满分享欲".to_string());
            }
            "menstrual" => {
                snapshot.somatic_tags.push("小腹坠胀微倦".to_string());
                snapshot.somatic_tags.push("渴望温和对待".to_string());
            }
            "luteal" if self.cycle_day / self.cycle_length_days.max(1) as f32 > 0.85 => {
                snapshot.somatic_tags.push("经前情绪略敏感".to_string());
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
