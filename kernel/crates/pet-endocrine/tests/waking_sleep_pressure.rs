//! Regression: after a full night's sleep she must not be drowsy again within the first waking hour
//! just because the host is at the Mac and she keeps glancing at the screen and chatting.

use pet_endocrine::EndocrineEngine;
use pet_spine::{LifecyclePhase, OrganismEvent, PetConfig};

fn bill(source: &str, stamina: f32, tokens: u64) -> OrganismEvent {
    OrganismEvent::MetabolicBill {
        source_limb: source.to_string(),
        stamina_spent: stamina,
        tokens_used: tokens,
        success: true,
        duration_ms: 1500,
    }
}

#[test]
fn first_waking_hour_of_screen_glances_and_chat_does_not_make_her_drowsy() {
    let cfg = PetConfig::default();
    let mut engine = EndocrineEngine::from_config(&cfg);
    engine.core.lifecycle_phase = LifecyclePhase::ActiveWork;
    engine.core.adenosine = 0.08; // just woke from a full night
    engine.core.stamina = 95.0;

    let start = 1_700_000_000_u64;
    let dt = 10_u64;
    let mut snap = engine.tick(1.0, start, &[]);
    // One hour, host active: a vision screen glance every 7.5 min (prompt + screenshot ~12k tokens)
    // and a chat turn every 5 min (~30k-token context).
    for step in 1..=360_u64 {
        let t = step * dt;
        let mut events = vec![OrganismEvent::DesktopDigestChanged {
            app: "Code".to_string(),
            bundle_id: "com.microsoft.VSCode".to_string(),
            title: "editor".to_string(),
            ocr_diff: String::new(),
            idle_secs: 2,
            privacy_redacted: false,
        }];
        if t % 450 == 0 {
            events.push(bill("situation_attention_gate", 0.15, 12_000));
        }
        if t % 300 == 0 {
            events.push(bill("llm:test:model", 1.0, 30_000));
        }
        snap = engine.tick(dt as f32, start + t, &events);
    }

    assert!(
        engine.core.adenosine < 0.35,
        "an hour of normal glancing and chatting must not saturate adenosine (got {:.2})",
        engine.core.adenosine
    );
    assert_ne!(snap.sleep_stage, "Drowsy", "she must not be drowsy an hour after a full night's sleep");
    assert!(snap.stamina > 70.0, "stamina should stay high an hour after waking (got {:.1})", snap.stamina);
}
