use chrono::{Datelike, Local, TimeZone, Timelike};
use pet_spine::{DutyRosterConfig, GlandPlugin, ModulatorSnapshot, OrganismEvent, TimeWindow};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DutyRosterPlugin {
    pub windows: Vec<TimeWindow>,
    pub overtime_until: Option<u64>,
    pub on_duty: bool,
    pub just_clocked_out_secs: f32,
    pub forced_overtime_cortisol: f32,
    pub recent_error_streak: u32,
}

impl DutyRosterPlugin {
    pub fn from_config(cfg: &DutyRosterConfig) -> Self {
        let start = cfg.start_hour as u16 * 60 + cfg.start_minute as u16;
        let end = cfg.end_hour as u16 * 60 + cfg.end_minute as u16;
        let windows = cfg
            .workdays
            .iter()
            .map(|&wd| TimeWindow {
                weekday: wd,
                start_minute_of_day: start,
                end_minute_of_day: end,
            })
            .collect();
        Self {
            windows,
            overtime_until: None,
            on_duty: false,
            just_clocked_out_secs: 0.0,
            forced_overtime_cortisol: 0.0,
            recent_error_streak: 0,
        }
    }

    pub fn is_within_duty(&self, now_unix: u64) -> bool {
        if let Some(until) = self.overtime_until {
            if now_unix < until {
                return true;
            }
        }
        let dt = Local
            .timestamp_opt(now_unix as i64, 0)
            .single()
            .unwrap_or_else(Local::now);
        let wd = dt.weekday().num_days_from_monday() as u8;
        let minute_of_day = (dt.hour() * 60 + dt.minute()) as u16;
        self.windows.iter().any(|w| {
            w.weekday == wd
                && minute_of_day >= w.start_minute_of_day
                && minute_of_day < w.end_minute_of_day
        })
    }
}

impl GlandPlugin for DutyRosterPlugin {
    fn id(&self) -> &'static str {
        "duty_roster"
    }

    fn tick(&mut self, dt_secs: f32, now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            match ev {
                OrganismEvent::ScheduleUpdated {
                    duty_windows,
                    overtime_until,
                } => {
                    if !duty_windows.is_empty() {
                        self.windows = duty_windows.clone();
                    }
                    self.overtime_until = *overtime_until;
                }
                OrganismEvent::MetabolicBill { success, .. } => {
                    if *success {
                        self.recent_error_streak = 0;
                    } else {
                        self.recent_error_streak = self.recent_error_streak.saturating_add(1);
                        self.forced_overtime_cortisol =
                            (self.forced_overtime_cortisol + 0.08).min(1.0);
                    }
                }
                OrganismEvent::UserPetted { intensity } => {
                    self.forced_overtime_cortisol =
                        (self.forced_overtime_cortisol - 0.12 * intensity).max(0.0);
                }
                _ => {}
            }
        }

        let was_on_duty = self.on_duty;
        self.on_duty = self.is_within_duty(now_unix);

        if was_on_duty && !self.on_duty {
            // Adrenaline withdrawal upon clocking out
            self.just_clocked_out_secs = 300.0;
        } else if self.just_clocked_out_secs > 0.0 {
            self.just_clocked_out_secs = (self.just_clocked_out_secs - dt_secs).max(0.0);
        }

        if !self.on_duty {
            // Slowly dissipate workplace cortisol when off duty
            self.forced_overtime_cortisol =
                (self.forced_overtime_cortisol - 0.002 * dt_secs).max(0.0);
        }
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        snapshot.on_duty = self.on_duty;
        let stamina_ratio = if snapshot.stamina_cap > 0.0 {
            snapshot.stamina / snapshot.stamina_cap
        } else {
            0.0
        };

        if self.on_duty && stamina_ratio < 0.35 {
            // Forced to stay awake on duty while exhausted -> workplace cortisol spikes!
            let penalty = (0.35 - stamina_ratio) * 2.2;
            snapshot.cortisol_stress =
                (snapshot.cortisol_stress + penalty + self.forced_overtime_cortisol).clamp(0.0, 1.0);
            snapshot.irritability = (snapshot.irritability + penalty * 0.6).clamp(0.0, 1.0);
            snapshot.somatic_tags.push("在岗硬撑黑眼圈".to_string());
        } else {
            snapshot.cortisol_stress =
                (snapshot.cortisol_stress + self.forced_overtime_cortisol * 0.5).clamp(0.0, 1.0);
        }

        if self.just_clocked_out_secs > 0.0 {
            // Off-duty adrenaline withdrawal: crash into sleep if tired
            if stamina_ratio < 0.45 {
                snapshot.sleep_drive = (snapshot.sleep_drive + 0.25).clamp(0.0, 1.0);
            }
            snapshot.somatic_tags.push("终于下班松口气".to_string());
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
