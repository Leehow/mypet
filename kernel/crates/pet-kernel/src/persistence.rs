//! Continuous Life Persistence & Offline Biological Time Catch-Up.
//!
//! Solves the continuity gap where restarting the app or rebooting macOS previously reset
//! physiological state (menstrual cycle day, sleep debt, stamina, caffeine, cortisol) back to
//! static config defaults because `last-handoff.json` was only written on hot-swap.
//!
//! Design:
//! - Periodic atomic persistence (every 60s + graceful shutdown) to BOTH `memory.db`
//!   (`digital_self_state` key `"endocrine_checkpoint"`) and `~/.pet/live/last-handoff.json`.
//! - Forward-compatible JSON catch-up: advances elapsed real time smoothly across all standard
//!   glands while preserving ANY newly added sibling-session fields (such as gut-brain glucose,
//!   ghrelin, GLP-1, wallet balance, etc.) untouched!

use anyhow::Result;
use chrono::{DateTime, Local, TimeZone, Timelike};
use pet_memory::MemoryStore;
use pet_spine::{PetPaths, StateHandoffBundle};
use serde_json::Value;

pub const CHECKPOINT_STATE_KEY: &str = "endocrine_checkpoint_v1";

/// Atomically persists the current physiological + working-memory checkpoint to both SQLite and disk.
pub fn save_life_checkpoint(
    memory: &MemoryStore,
    paths: &PetPaths,
    bundle: &StateHandoffBundle,
) -> Result<()> {
    let json = serde_json::to_string_pretty(bundle)?;
    let _ = memory.set_self_state_json(CHECKPOINT_STATE_KEY, &json);

    let target = paths.handoff_checkpoint_file();
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = target.with_extension("json.tmp");
    std::fs::write(&tmp, &json)?;
    std::fs::rename(&tmp, &target)?;
    Ok(())
}

/// Loads the freshest available checkpoint from either `memory.db` or `~/.pet/live/last-handoff.json`.
pub fn load_latest_life_checkpoint(
    memory: &MemoryStore,
    paths: &PetPaths,
) -> Option<StateHandoffBundle> {
    let from_db = memory
        .get_self_state_json(CHECKPOINT_STATE_KEY)
        .ok()
        .flatten()
        .and_then(|(raw, _)| serde_json::from_str::<StateHandoffBundle>(&raw).ok());

    let from_file = std::fs::read_to_string(paths.handoff_checkpoint_file())
        .ok()
        .and_then(|raw| serde_json::from_str::<StateHandoffBundle>(&raw).ok());

    match (from_db, from_file) {
        (Some(a), Some(b)) => {
            if a.exported_at_unix >= b.exported_at_unix {
                Some(a)
            } else {
                Some(b)
            }
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Applies realistic offline elapsed-time biological catch-up to a restored `StateHandoffBundle`
/// so yesterday's DaFeiYu and today's DaFeiYu remain one continuous living individual.
/// Returns a concise human-readable catch-up log string when elapsed >= 60s.
pub fn apply_offline_biological_catchup(
    bundle: &mut StateHandoffBundle,
    now_unix: u64,
) -> Option<String> {
    if bundle.exported_at_unix == 0 || now_unix <= bundle.exported_at_unix {
        return None;
    }
    let elapsed_secs = now_unix.saturating_sub(bundle.exported_at_unix);
    if elapsed_secs < 15 {
        return None;
    }
    // Cap absurd clock-skew jumps at 60 days
    let dt = (elapsed_secs.min(60 * 86_400)) as f64;
    let dt_days = dt / 86_400.0;

    // 1. Advance menstrual cycle day continuously by real wall-clock time!
    if let Some(hc) = bundle.gland_states.get_mut("hormone_cycle").and_then(Value::as_object_mut) {
        let enabled = hc.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        if enabled {
            let len = hc
                .get("cycle_length_days")
                .and_then(Value::as_u64)
                .unwrap_or(28)
                .max(21) as f64;
            let cur_day = hc.get("cycle_day").and_then(Value::as_f64).unwrap_or(9.0);
            let total = cur_day + dt_days;
            let wraps = (total / len).floor().max(0.0) as u64;
            let next_day = total.rem_euclid(len);
            hc.insert("cycle_day".to_string(), Value::from(next_day));
            if wraps > 0 {
                let prev_cycles = hc
                    .get("completed_cycles")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                hc.insert("completed_cycles".to_string(), Value::from(prev_cycles + wraps));
            }
        }
    }

    // 2. Exponential clearance of acute HPA stress cortisol (half-life ~ 60 min)
    if let Some(hpa) = bundle.gland_states.get_mut("circadian_hpa").and_then(Value::as_object_mut) {
        if let Some(cort) = hpa.get("acute_cortisol_ug").and_then(Value::as_f64) {
            let decayed = cort * (-dt * (2.0_f64.ln() / 3600.0)).exp();
            hpa.insert(
                "acute_cortisol_ug".to_string(),
                Value::from(if decayed < 0.02 { 0.0 } else { decayed }),
            );
        }
    }

    // 3. Clearance of caffeine, comfort warmth, and sugar boost in metabolic_diet (preserving all unknown gut-brain fields!)
    if let Some(diet) = bundle.gland_states.get_mut("metabolic_diet").and_then(Value::as_object_mut) {
        if let Some(caf) = diet.get("caffeine_level").and_then(Value::as_f64) {
            let next_caf = caf * (-dt * (2.0_f64.ln() / 7200.0)).exp();
            diet.insert(
                "caffeine_level".to_string(),
                Value::from(if next_caf < 0.01 { 0.0 } else { next_caf }),
            );
        }
        if let Some(warm) = diet.get("comfort_warmth").and_then(Value::as_f64) {
            let next_warm = warm * (-dt * (2.0_f64.ln() / 3600.0)).exp();
            diet.insert(
                "comfort_warmth".to_string(),
                Value::from(if next_warm < 0.01 { 0.0 } else { next_warm }),
            );
        }
        if let Some(sugar) = diet.get("sugar_boost").and_then(Value::as_f64) {
            diet.insert("sugar_boost".to_string(), Value::from((sugar - 0.05 * dt).max(0.0)));
        }
        // If offline > 2h and blood_glucose_mg_dl / ghrelin exist (from sibling gut-brain engine), drift gently toward fasting baseline
        if dt >= 7200.0 {
            if let Some(bg) = diet.get("blood_glucose_mg_dl").and_then(Value::as_f64) {
                let fasting = 88.0_f64;
                let alpha = 1.0 - (-dt / 10_800.0).exp();
                diet.insert("blood_glucose_mg_dl".to_string(), Value::from(bg + (fasting - bg) * alpha));
            }
        }
    }

    // 4. Clear short phasic cardiac impulses
    if let Some(card) = bundle.gland_states.get_mut("cardiac_autonomic").and_then(Value::as_object_mut) {
        if let Some(imp) = card.get("phasic_hr_impulse").and_then(Value::as_f64) {
            card.insert("phasic_hr_impulse".to_string(), Value::from(imp * (-dt / 22.0).exp()));
        }
        if let Some(drop) = card.get("phasic_hrv_drop").and_then(Value::as_f64) {
            card.insert("phasic_hrv_drop".to_string(), Value::from(drop * (-dt / 35.0).exp()));
        }
    }

    // 5. Drift subjective monoamines gently toward healthy independent homeostatic baselines
    if let Some(aff) = bundle.gland_states.get_mut("subjective_affect").and_then(Value::as_object_mut) {
        let rate = 1.0 - (-dt / 2400.0).exp();
        for (field, base) in [
            ("dopamine_seeking", 0.58_f64),
            ("serotonin_serenity", 0.70_f64),
            ("noradrenaline_arousal", 0.28_f64),
            ("oxytocin_bond", 0.55_f64),
        ] {
            if let Some(cur) = aff.get(field).and_then(Value::as_f64) {
                aff.insert(field.to_string(), Value::from(cur + (base - cur) * rate));
            }
        }
        if let Some(longing) = aff.get("social_longing").and_then(Value::as_f64) {
            aff.insert(
                "social_longing".to_string(),
                Value::from((longing + (dt / 1800.0).min(0.65)).clamp(0.0, 0.88)),
            );
        }
    }

    // 6. Core ATP / Adenosine / Sleep Debt catch-up:
    // If offline >= 4h crossing nighttime (or >= 7h anytime), credit a full natural offline sleep recovery!
    let crossed_night = did_span_overlap_night(bundle.exported_at_unix, now_unix);
    let slept_offline = (elapsed_secs >= 4 * 3600 && crossed_night) || elapsed_secs >= 7 * 3600;

    if let Some(core) = bundle.endocrine_core.as_object_mut() {
        let cap = core
            .get("base_stamina_cap")
            .and_then(Value::as_f64)
            .unwrap_or(100.0);
        if slept_offline {
            core.insert("stamina".to_string(), Value::from((cap * 0.94).min(100.0)));
            core.insert("adenosine".to_string(), Value::from(0.06));
            core.insert("awake_secs".to_string(), Value::from(0.0));
            core.insert("idle_secs".to_string(), Value::from(0.0));
            core.insert("sleep_inertia_secs".to_string(), Value::from(0.0));
            core.insert("base_irritability".to_string(), Value::from(0.02));
            core.insert("lifecycle_phase".to_string(), Value::from("ActiveWork"));
            if let Some(sa) = bundle
                .gland_states
                .get_mut("sleep_architecture")
                .and_then(Value::as_object_mut)
            {
                let prev_debt = sa.get("sleep_debt").and_then(Value::as_f64).unwrap_or(0.08);
                sa.insert("sleep_debt".to_string(), Value::from((prev_debt * 0.30).max(0.03)));
                sa.insert("current_stage".to_string(), Value::from("Wake"));
                sa.insert("was_asleep".to_string(), Value::from(false));
                sa.insert("rem_therapy_buffer".to_string(), Value::from(0.65));
            }
            if let Some(intero) = bundle
                .gland_states
                .get_mut("interoception")
                .and_then(Value::as_object_mut)
            {
                intero.insert("mental_fatigue".to_string(), Value::from(0.06));
                intero.insert("social_saturation".to_string(), Value::from(0.05));
            }
        } else {
            // Short offline break (minutes to <4h): do NOT magically refill awake ATP to 100%;
            // apply mild basal awake drain while gently cooling down cognitive mental_fatigue!
            let stamina = core.get("stamina").and_then(Value::as_f64).unwrap_or(80.0);
            let adenosine = core.get("adenosine").and_then(Value::as_f64).unwrap_or(0.15);
            let irrit = core.get("base_irritability").and_then(Value::as_f64).unwrap_or(0.05);
            let inertia = core.get("sleep_inertia_secs").and_then(Value::as_f64).unwrap_or(0.0);
            let min_keep = (stamina * 0.85).max(12.0);
            core.insert(
                "stamina".to_string(),
                Value::from((stamina - 0.0007 * dt).max(min_keep).min(cap)),
            );
            core.insert(
                "adenosine".to_string(),
                Value::from((adenosine + (0.45 / 57_600.0) * dt).min(0.85)),
            );
            core.insert("base_irritability".to_string(), Value::from((irrit * (-dt / 1800.0).exp()).max(0.0)));
            core.insert("sleep_inertia_secs".to_string(), Value::from((inertia - dt).max(0.0)));
            if let Some(intero) = bundle
                .gland_states
                .get_mut("interoception")
                .and_then(Value::as_object_mut)
            {
                if let Some(mf) = intero.get("mental_fatigue").and_then(Value::as_f64) {
                    let cooled = 0.12 + (mf - 0.12) * (-dt / 1800.0).exp();
                    intero.insert("mental_fatigue".to_string(), Value::from(cooled.clamp(0.04, 1.0)));
                }
            }
        }
    }

    bundle.exported_at_unix = now_unix;

    if elapsed_secs >= 60 {
        let mins = elapsed_secs / 60;
        let hrs = elapsed_secs as f64 / 3600.0;
        if slept_offline {
            Some(format!(
                "离线 {:.1} 小时（已自然结算离线睡眠修复、推进生理周期并清除了睡眠债）",
                hrs
            ))
        } else {
            Some(format!("离线 {mins} 分钟（已连续推进生理节律与代谢衰减）"))
        }
    } else {
        None
    }
}

fn did_span_overlap_night(start_unix: u64, end_unix: u64) -> bool {
    if end_unix.saturating_sub(start_unix) >= 18 * 3600 {
        return true;
    }
    let start_h = Local
        .timestamp_opt(start_unix as i64, 0)
        .single()
        .map(|d| d.hour())
        .unwrap_or(12);
    let end_h = Local
        .timestamp_opt(end_unix as i64, 0)
        .single()
        .map(|d| d.hour())
        .unwrap_or(12);
    // Night window: 23:00 .. 06:59
    start_h >= 23 || start_h < 7 || end_h >= 23 || end_h < 7 || end_h < start_h
}

/// One-time migration/backfill: if SQLite `dialog_turns` is empty on boot and the SwiftUI shell's
/// `~/.pet/live/chat-history.json` exists, imports the latest `max_turns` genuine user/assistant
/// conversation turns so continuity is preserved immediately across upgrades and restarts.
pub fn seed_dialog_turns_from_chat_history(
    memory: &MemoryStore,
    paths: &PetPaths,
    max_turns: usize,
) -> usize {
    if max_turns == 0 || memory.dialog_turn_count().unwrap_or(0) > 0 {
        return 0;
    }
    let history_path = paths.live_dir().join("chat-history.json");
    seed_dialog_turns_from_path(memory, &history_path, max_turns)
}

pub(crate) fn seed_dialog_turns_from_path(
    memory: &MemoryStore,
    history_path: &std::path::Path,
    max_turns: usize,
) -> usize {
    let Ok(raw) = std::fs::read_to_string(history_path) else {
        return 0;
    };
    let Ok(items) = serde_json::from_str::<Vec<Value>>(&raw) else {
        return 0;
    };

    let now_unix = chrono::Utc::now().timestamp().max(0) as u64;
    let mut filtered: Vec<(String, String, u64)> = Vec::new();
    for item in items {
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if text.is_empty() {
            continue;
        }
        let is_user = item
            .get("isUser")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Filter out system/config toast bubbles so dialog context stays pure
        if !is_user {
            let is_system_toast = text.starts_with("⚙ 配置已生效")
                || text.starts_with("🧠 已切换大脑为")
                || item
                    .get("toolTrace")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter().filter_map(Value::as_str).any(|t| {
                            t == "config.reload" || t.starts_with("llm.switch:")
                        })
                    })
                    .unwrap_or(false);
            if is_system_toast {
                continue;
            }
        }
        let ts_unix = item
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.timestamp().max(0) as u64)
            .unwrap_or(now_unix);
        let role = if is_user { "user" } else { "assistant" };
        filtered.push((role.to_string(), text.to_string(), ts_unix));
    }

    let start = filtered.len().saturating_sub(max_turns);
    let mut seeded = 0usize;
    for (role, text, ts_unix) in filtered.into_iter().skip(start) {
        if memory.record_dialog_turn(&role, &text, ts_unix).is_ok() {
            seeded += 1;
        }
    }
    seeded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn offline_catchup_advances_cycle_day_and_credits_overnight_sleep() {
        let mut glands = HashMap::new();
        glands.insert(
            "hormone_cycle".to_string(),
            serde_json::json!({
                "enabled": true,
                "cycle_length_days": 28,
                "cycle_day": 9.0
            }),
        );
        glands.insert(
            "circadian_hpa".to_string(),
            serde_json::json!({ "acute_cortisol_ug": 10.0 }),
        );
        glands.insert(
            "metabolic_diet".to_string(),
            serde_json::json!({
                "caffeine_level": 1.0,
                "comfort_warmth": 1.0,
                "sugar_boost": 10.0,
                "custom_sibling_field": 42
            }),
        );
        glands.insert(
            "sleep_architecture".to_string(),
            serde_json::json!({ "sleep_debt": 0.60 }),
        );

        let mut bundle = StateHandoffBundle {
            schema_version: 1,
            exported_at_unix: 1_700_000_000,
            endocrine_core: serde_json::json!({
                "stamina": 22.0,
                "base_stamina_cap": 100.0,
                "adenosine": 0.82,
                "lifecycle_phase": "ActiveWork"
            }),
            gland_states: glands,
            suspended_surf_url: None,
            suspended_surf_notes: Vec::new(),
            pending_prompts: Vec::new(),
            working_memory_lines: Vec::new(),
        };

        // Advance 12 hours (overnight)
        let msg = apply_offline_biological_catchup(&mut bundle, 1_700_000_000 + 12 * 3600);
        assert!(msg.is_some());

        let new_day = bundle.gland_states["hormone_cycle"]["cycle_day"].as_f64().unwrap();
        assert!((new_day - 9.5).abs() < 0.01);
        assert!(bundle.endocrine_core["stamina"].as_f64().unwrap() >= 90.0);
        assert!(bundle.endocrine_core["adenosine"].as_f64().unwrap() < 0.10);
        assert!(bundle.gland_states["sleep_architecture"]["sleep_debt"].as_f64().unwrap() < 0.25);
        // Preserves sibling session's custom fields untouched!
        assert_eq!(bundle.gland_states["metabolic_diet"]["custom_sibling_field"], 42);
    }

    #[test]
    fn seed_dialog_turns_filters_config_toasts_and_preserves_order() {
        let store = MemoryStore::open_in_memory().unwrap();
        let tmp = std::env::temp_dir().join(format!(
            "pet-chat-seed-test-{}.json",
            uuid::Uuid::new_v4()
        ));
        let payload = serde_json::json!([
            {
                "text": "⚙ 配置已生效：auto",
                "timestamp": "2026-11-30T17:20:00Z",
                "isUser": false,
                "toolTrace": ["config.reload"]
            },
            {
                "text": "那你呢主人，最近有没有什么纯粹图个开心的小爱好呀？",
                "timestamp": "2026-11-30T17:21:57Z",
                "isUser": false,
                "toolTrace": ["opencode-go/deepseek-v4.1-flash"]
            },
            {
                "text": "我把你造出来算不算？",
                "timestamp": "2026-11-30T17:23:00Z",
                "isUser": true,
                "toolTrace": []
            }
        ]);
        std::fs::write(&tmp, serde_json::to_string(&payload).unwrap()).unwrap();

        let seeded = seed_dialog_turns_from_path(&store, &tmp, 40);
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(seeded, 2);

        let turns = store.recent_dialog_turns(10).unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].role, "assistant");
        assert!(turns[0].content.contains("小爱好"));
        assert_eq!(turns[1].role, "user");
        assert_eq!(turns[1].content, "我把你造出来算不算？");
    }
}
