use pet_spine::{ModulatorSnapshot, SleepEnergySample};
use std::path::PathBuf;

const MAX_WINDOW_SECS: u64 = 24 * 3600;
const MAX_SAMPLES: usize = 1600;
const SAMPLE_INTERVAL_SECS: u64 = 60;

/// Real recorded 24-hour sleep-stage & energy (ATP) timeline persisted to `~/.pet/live/sleep_history.json`.
/// Records every sleep-stage transition immediately and samples every 60s so the Dashboard plots
/// DaFeiYu's genuine past sleep & energy history instead of a predicted/hypothetical hypnogram.
pub struct SleepHistoryLog {
    path: PathBuf,
    samples: Vec<SleepEnergySample>,
    last_stage: String,
    last_saved_ts: u64,
}

impl SleepHistoryLog {
    pub fn load_or_default(path: PathBuf) -> Self {
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        let mut samples: Vec<SleepEnergySample> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let cutoff = now.saturating_sub(MAX_WINDOW_SECS);
        samples.retain(|s| s.ts_unix >= cutoff);
        let last_stage = samples
            .last()
            .map(|s| s.sleep_stage.clone())
            .unwrap_or_default();
        let last_saved_ts = samples.last().map(|s| s.ts_unix).unwrap_or(0);
        Self {
            path,
            samples,
            last_stage,
            last_saved_ts,
        }
    }

    /// Appends a real telemetry point whenever the sleep stage changes OR >= 60s elapsed since last sample.
    pub fn record_if_due(&mut self, now_unix: u64, snap: &ModulatorSnapshot) {
        let stage_changed = !self.last_stage.is_empty() && snap.sleep_stage != self.last_stage;
        let interval_due = self.samples.is_empty()
            || now_unix.saturating_sub(self.last_saved_ts) >= SAMPLE_INTERVAL_SECS;
        if !stage_changed && !interval_due {
            return;
        }

        let stamina_pct = if snap.stamina_cap > 0.0 {
            ((snap.stamina / snap.stamina_cap) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };

        self.samples.push(SleepEnergySample {
            ts_unix: now_unix,
            sleep_stage: snap.sleep_stage.clone(),
            stamina_pct: (stamina_pct * 10.0).round() / 10.0,
            heart_rate_bpm: snap.heart_rate_bpm.round(),
            sleep_debt_pct: ((snap.sleep_debt * 100.0).clamp(0.0, 100.0) * 10.0).round() / 10.0,
        });

        let cutoff = now_unix.saturating_sub(MAX_WINDOW_SECS);
        self.samples.retain(|s| s.ts_unix >= cutoff);
        if self.samples.len() > MAX_SAMPLES {
            let excess = self.samples.len() - MAX_SAMPLES;
            self.samples.drain(0..excess);
        }

        self.last_stage = snap.sleep_stage.clone();
        self.last_saved_ts = now_unix;
        let _ = self.save();
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let bytes = serde_json::to_vec(&self.samples).unwrap_or_default();
        std::fs::write(&tmp, bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}
