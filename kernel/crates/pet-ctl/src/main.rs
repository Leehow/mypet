use anyhow::{bail, Context, Result};
use pet_memory::MemoryStore;
use pet_spine::{
    read_frame, write_frame, CapabilityTicket, CommandAction, IpcEnvelope, KernelMessage,
    OrganismEvent, PetPaths, ShellMessage,
};
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::UnixStream;
use uuid::Uuid;

fn print_usage() {
    eprintln!(
        r#"petctl — Cyber-Pet CLI for humans & Coding Agents (agy)

Usage:
  petctl [--json] <command> [args...]

Live Control Commands (via ~/.pet/run/stem.sock):
  status                                  Fetch live ModulatorSnapshot (ATP, cortisol, phase, tags)
  chat <prompt> [--attach <path>]         Send prompt (optionally with Drag-to-Grant file ticket)
  surf [url]                              Trigger built-in silent Headless Browser surfing
  model <auto|openai-compat|offline|...>  Live-switch LLM engine (OpenAI-compat / Auto / Grok / DeepSeek)
        [--model <id>] [--reasoning <lvl>]
  feed <americano_coffee|hot_cocoa|heat_patch|snack>
  pet [intensity]                         Pet the organism (default 1.0)
  sleep | wake                            Force NREM sleep or wake up
  hormone-day <1..28>                     Set hormone cycle day for debugging
  overtime <hours>                        Set temporary duty overtime window
  evolve <target_crate> <description>     Trigger Crucible self-evolution surgery
  signoff <request_id> <approve|reject>   Approve or reject a pending Sign-Off Slip
  remote <on|off|status|rotate> [origin]  Toggle/inspect DeepWood Host API v2 remote control
  watch                                   Stream live KernelMessage NDJSON events from stem.sock

Offline / Direct SQLite Inspection (~/.pet/live/memory.db):
  memory search <query>                   Run hybrid FTS5 + dense vector RRF search
  memory recall <text>                    Show which memories the pet would associate with <text>
  memory tools                            List harvested CLI + DreamForge script/Wasm tools
  memory cases                            List Crucible self-evolution clinical cases
"#
    );
}

#[tokio::main]
async fn main() -> Result<()> {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let mut json_mode = false;
    let mut args = Vec::new();
    for a in raw_args {
        if a == "--json" {
            json_mode = true;
        } else {
            args.push(a);
        }
    }

    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_usage();
        return Ok(());
    }

    let paths = PetPaths::from_env_or_default();

    // Direct SQLite memory inspection commands (work even while daemon is offline)
    if args[0] == "memory" {
        let store = MemoryStore::open(&paths.memory_db())?;
        match args.get(1).map(String::as_str) {
            Some("search") => {
                let query = args[2..].join(" ");
                let hits = store.search_semantic_facts(&query, 10)?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&hits)?);
                } else {
                    for h in hits {
                        println!("[{}] ({:.4}) {}: {}", h.category, h.rrf_score, h.subject, h.content);
                    }
                }
            }
            Some("recall") => {
                // Same scorer the pet uses to relate the current topic/situation to past memories
                // (default tuning; the live thresholds are in ~/.pet/live/knowledge_recall.toml).
                let query = args[2..].join(" ");
                let cue = vec![pet_memory::CuePart { text: query, weight: 1.0 }];
                let hits = store.associative_recall(
                    &cue,
                    &pet_memory::RecallTuning::default(),
                    &std::collections::HashSet::new(),
                    12,
                )?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&hits)?);
                } else {
                    for h in hits {
                        let when = chrono::DateTime::from_timestamp(h.when_unix, 0)
                            .map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                            .unwrap_or_default();
                        let text: String = h.text.chars().take(110).collect();
                        println!("{:.3} [{:?} {}] {}", h.score, h.source, when, text);
                        for l in h.links {
                            println!("        {l}");
                        }
                    }
                }
            }
            Some("tools") => {
                let tools = store.list_tools()?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&tools)?);
                } else {
                    for t in tools {
                        println!(
                            "{:<22} tier={:<14} atp={:<4.1} calls={:<4} avg={}ms  {}",
                            t.name, t.active_tier, t.stamina_cost, t.call_count, t.avg_latency_ms, t.description
                        );
                    }
                }
            }
            Some("kg") => {
                let query = args[2..].join(" ");
                let (ent, edges_cnt) = store.kg_stats()?;
                let ext = store.external_entropy_ratio()?;
                let edges = store.expand_kg_subgraph(&query, 20)?;
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "entities": ent,
                            "edges_total": edges_cnt,
                            "external_entropy_ratio": ext,
                            "subgraph": edges,
                        }))?
                    );
                } else {
                    println!(
                        "KG Stats: {} entities, {} edges, external_entropy={:.0}%",
                        ent,
                        edges_cnt,
                        ext * 100.0
                    );
                    for e in edges {
                        println!(
                            "  {} --[{}]--> {} [{}] ({})",
                            e.src_name, e.relation, e.dst_name, e.source_ring, e.evidence
                        );
                    }
                }
            }
            Some("artifacts") => {
                let query = args[2..].join(" ");
                let (total, indexed, dreamed) = store.host_artifact_stats()?;
                let list = if query.trim().is_empty() {
                    let mut all = store.list_host_artifacts_at_stage(2, 10)?;
                    all.extend(store.list_host_artifacts_at_stage(1, 10)?);
                    all.extend(store.list_host_artifacts_at_stage(0, 10)?);
                    all
                } else {
                    store.search_host_artifacts(&query, 15)?
                };
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "total": total,
                            "indexed": indexed,
                            "dream_synthesized": dreamed,
                            "artifacts": list,
                        }))?
                    );
                } else {
                    println!(
                        "Host Artifacts: total={total} | indexed={indexed} | dream_synthesized={dreamed}"
                    );
                    for a in list {
                        println!(
                            "  [stage={} | {} | {}] {} — {}",
                            a.analyzed_stage,
                            a.kind,
                            a.domain,
                            a.title,
                            a.summary.chars().take(72).collect::<String>()
                        );
                    }
                }
            }
            Some("goals") => {
                let goals = store.list_autonomous_goals(None, 20)?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&goals)?);
                } else {
                    for g in goals {
                        println!(
                            "[{} | {} | {:.0}%] {} — next: {}",
                            g.status,
                            g.motivation_source,
                            g.progress * 100.0,
                            g.title,
                            g.next_step
                        );
                    }
                }
            }
            Some("diary") => {
                let entries = store.recent_diary_entries(15)?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&entries)?);
                } else {
                    for d in entries {
                        println!(
                            "[{} | {} | {}] 《{}》 {}",
                            d.entry_date,
                            d.entry_kind,
                            d.memory_realm,
                            d.title,
                            d.content.chars().take(100).collect::<String>()
                        );
                    }
                }
            }
            Some("opinions") => {
                let ivs = store.list_interests_values(None, None, 30)?;
                let shifts = store.recent_opinion_shifts(10)?;
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "interests_values": ivs,
                            "opinion_shifts": shifts,
                        }))?
                    );
                } else {
                    for iv in ivs {
                        println!(
                            "[{} | {} | aff={:+.2}] {} — {}",
                            iv.owner_scope, iv.kind, iv.affinity, iv.topic, iv.stance_summary
                        );
                    }
                    if !shifts.is_empty() {
                        println!("Recent Opinion Shifts:");
                        for s in shifts {
                            println!(
                                "  {} : '{}' -> '{}' ({})",
                                s.topic, s.previous_view, s.new_view, s.trigger_reason
                            );
                        }
                    }
                }
            }
            Some("kg5") => {
                let st = store.kg_stats_five_models()?;
                let trust = store.relationship_trust_score()?;
                let ms = store.recent_relationship_milestones(10)?;
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "five_models": st,
                            "relationship_trust": trust,
                            "milestones": ms,
                        }))?
                    );
                } else {
                    println!(
                        "5-Model KG: Self={} | User={} | World={} | Environment={} | Relationship={} (Milestones={}, Trust={:.0}%) | TotalEdges={}",
                        st.self_entities,
                        st.user_entities,
                        st.world_entities,
                        st.environment_entities,
                        st.relationship_entities,
                        st.milestone_count,
                        trust * 100.0,
                        st.total_edges
                    );
                    for m in ms {
                        println!("  [{}] {} — {}", m.kind, m.title, m.summary);
                    }
                }
            }
            Some("cases") => {
                let cases = store.list_evolution_cases(20)?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&cases)?);
                } else {
                    for c in cases {
                        println!(
                            "{} crate={} pain={} surgeon={} status={}",
                            c.case_id, c.target_crate, c.pain_kind, c.surgeon_agent, c.status
                        );
                    }
                }
            }
            _ => print_usage(),
        }
        return Ok(());
    }

    if args[0] == "skills" {
        let skills_dir = paths.workbench_skills_dir();
        let mut custom_entries: Vec<serde_json::Value> = Vec::new();
        if let Ok(read_dir) = std::fs::read_dir(&skills_dir) {
            let mut items: Vec<_> = read_dir.filter_map(|e| e.ok()).collect();
            items.sort_by_key(|e| e.file_name());
            for ent in items {
                let p = ent.path();
                let name = ent.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if p.is_dir() && p.join("SKILL.md").is_file() {
                    let has_py = p.join("scripts/run.py").is_file();
                    let has_sh = p.join("scripts/run.sh").is_file();
                    custom_entries.push(serde_json::json!({
                        "id": name,
                        "skill_md": p.join("SKILL.md").display().to_string(),
                        "executable": if has_py { "scripts/run.py" } else if has_sh { "scripts/run.sh" } else { "" },
                    }));
                } else if p.is_file() && name.ends_with(".md") {
                    custom_entries.push(serde_json::json!({
                        "id": name.trim_end_matches(".md"),
                        "skill_md": p.display().to_string(),
                        "executable": "",
                    }));
                }
            }
        }
        let secret_keys: Vec<String> = std::fs::read_to_string(skills_dir.join(".secrets.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        if json_mode {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "skills_dir": skills_dir.display().to_string(),
                    "custom_skills": custom_entries,
                    "secret_keys": secret_keys,
                }))?
            );
        } else {
            println!("Skills dir: {}", skills_dir.display());
            if custom_entries.is_empty() {
                println!("  (no custom skills yet)");
            } else {
                for item in &custom_entries {
                    println!(
                        "  - {} [exec={}] -> {}",
                        item["id"].as_str().unwrap_or(""),
                        item["executable"].as_str().unwrap_or("none"),
                        item["skill_md"].as_str().unwrap_or("")
                    );
                }
            }
            println!("Configured secret keys (values hidden): {:?}", secret_keys);
        }
        return Ok(());
    }

    // Connect to Ring 0 pet-stem socket
    let sock_path = paths.stem_socket();
    let mut stream = UnixStream::connect(&sock_path).await.with_context(|| {
        format!(
            "cannot connect to `{}` — start pet-stem first (e.g. ./scripts/dev.sh)",
            sock_path.display()
        )
    })?;

    // Handshake
    write_frame(
        &mut stream,
        &IpcEnvelope::new(ShellMessage::Hello {
            client_name: "petctl".to_string(),
            version: "0.1.0".to_string(),
        }),
    )
    .await?;

    match args[0].as_str() {
        "status" => {
            let snap = wait_for_message(&mut stream, Duration::from_secs(5), |m| {
                matches!(m, KernelMessage::ModulatorSnapshot { .. })
            })
            .await?;
            if let Some(KernelMessage::ModulatorSnapshot { snapshot }) = snap {
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&snapshot)?);
                } else {
                    println!(
                        "Phase: {:?} | SleepStage: {} (Depth {:.0}% · Eff {:.0}% · Debt {:.0}% · Spindles {:.0}% · Frag {:.0}%) | Pose: {} | OnDuty: {}\nActivity: {}\nCardiac: {:.0} bpm (RHR {:.0} · HRV {:.0} ms · Vagal {:.0}% · Resp {:.1}/m · {}) | AgentLoad: {:.0}% ({} tasks · {})\nLövheim: {} | Mindset: {} ({:.0}%) | DA:{:.0}% 5-HT:{:.0}% NA:{:.0}% OXT:{:.0}% Autonomy:{:.0}%\nInteroception: Endorphin:{:.0}% Adrenaline:{:.0}% MentalFatigue:{:.0}% Discomfort:{:.0}% SocialSat:{:.0}% Safety:{:.0}% ExprDrive:{:.0}% | Motivation: {}\nGenome: {} | Personality: {}\nATP: {:.1}/{:.1} (Burn {:.2}x) | SleepDrive: {:.0}% | CogEntropy: {:.0}% | MotionEnergy: {:.2}x | Voice: {:.2}x spd / {:.2}x pitch\nGutBrain: Glucose {:.0} mg/dL · Ghrelin {:.0} pg/mL · GLP-1 {:.0} ng/L · Hunger {:+.2} ({}) | GABA-A Mismatch: {:.0}%\nWallet: {} 🐚 (Earned {} · Tips {}) | Keepsakes: {:?} | Begging: {} | Craving: {}\nCortisol: {:.1} ug/dL ({:.0}%) | Melatonin: {:.1} pg/mL | Testosterone: {:.1} ng/dL | LocalHour: {:04.1}h\nHPG Cycle: Day {:.1}/{} ({}) | E2:{:.0} pg/mL P4:{:.1} ng/mL LH:{:.1} FSH:{:.1} ALLO:{:.2} nM BBT:{:.2}°C\nSpeechStyle: {}\nBehavior: {}\nReactBudget: {} steps | Somatic: {:?}",
                        snapshot.lifecycle_phase,
                        snapshot.sleep_stage,
                        snapshot.sleep_depth * 100.0,
                        snapshot.sleep_efficiency * 100.0,
                        snapshot.sleep_debt * 100.0,
                        snapshot.sleep_spindle_index * 100.0,
                        snapshot.sleep_fragmentation * 100.0,
                        snapshot.avatar_pose_hint,
                        snapshot.on_duty,
                        snapshot.current_activity,
                        snapshot.heart_rate_bpm,
                        snapshot.resting_hr_bpm,
                        snapshot.hrv_rmssd_ms,
                        snapshot.vagal_tone * 100.0,
                        snapshot.respiratory_rate_bpm,
                        snapshot.cardiac_state_label,
                        snapshot.agent_workload * 100.0,
                        snapshot.active_agent_tasks,
                        snapshot.agent_workload_label,
                        snapshot.lovheim_affect,
                        snapshot.mindset_state,
                        snapshot.mindset_resilience * 100.0,
                        snapshot.dopamine_seeking * 100.0,
                        snapshot.serotonin_serenity * 100.0,
                        snapshot.noradrenaline_arousal * 100.0,
                        snapshot.oxytocin_bond * 100.0,
                        snapshot.autonomy_drive * 100.0,
                        snapshot.endorphin * 100.0,
                        snapshot.adrenaline * 100.0,
                        snapshot.mental_fatigue * 100.0,
                        snapshot.discomfort * 100.0,
                        snapshot.social_saturation * 100.0,
                        snapshot.felt_safety * 100.0,
                        snapshot.expression_drive * 100.0,
                        snapshot.dominant_motivation,
                        snapshot.genome_summary,
                        snapshot.personality_summary,
                        snapshot.stamina,
                        snapshot.stamina_cap,
                        snapshot.metabolic_burn_mult,
                        snapshot.sleep_drive * 100.0,
                        snapshot.cognitive_entropy * 100.0,
                        snapshot.motion_energy,
                        snapshot.voice_speed_mult,
                        snapshot.voice_pitch_mult,
                        snapshot.blood_glucose_mg_dl,
                        snapshot.ghrelin_pg_ml,
                        snapshot.glp1_ng_l,
                        snapshot.interoceptive_hunger,
                        snapshot.metabolic_state_label,
                        snapshot.gaba_a_receptor_mismatch * 100.0,
                        snapshot.shell_coins,
                        snapshot.total_coins_earned,
                        snapshot.total_tips_received,
                        snapshot.owned_keepsakes,
                        snapshot.hungry_begging_active,
                        snapshot.current_craving_reason,
                        snapshot.cortisol_ug_dl,
                        snapshot.cortisol_stress * 100.0,
                        snapshot.melatonin_pg_ml,
                        snapshot.testosterone_ng_dl,
                        snapshot.circadian_local_hour,
                        snapshot.cycle_day,
                        snapshot.cycle_length_days,
                        snapshot.hormone_phase,
                        snapshot.estradiol_pg_ml,
                        snapshot.progesterone_ng_ml,
                        snapshot.lh_miu_ml,
                        snapshot.fsh_miu_ml,
                        snapshot.allopregnanolone_nm,
                        snapshot.basal_body_temp_c,
                        snapshot.speech_style_cue,
                        snapshot.endocrine_behavior_summary,
                        snapshot.max_react_steps,
                        snapshot.somatic_tags
                    );
                }
            } else {
                bail!("timed out waiting for ModulatorSnapshot");
            }
        }

        "chat" => {
            let mut prompt_parts = Vec::new();
            let mut attached_paths = Vec::new();
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--attach" {
                    if let Some(p) = args.get(i + 1) {
                        attached_paths.push(PathBuf::from(p));
                        i += 2;
                        continue;
                    }
                }
                prompt_parts.push(args[i].clone());
                i += 1;
            }
            let text = prompt_parts.join(" ");
            if text.is_empty() {
                bail!("usage: petctl chat <prompt> [--attach <path>]");
            }
            let mut img_paths: Vec<String> = Vec::new();
            for p in &attached_paths {
                if matches!(
                    p.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref(),
                    Some("png") | Some("jpg") | Some("jpeg") | Some("webp")
                ) {
                    img_paths.push(p.to_string_lossy().to_string());
                }
            }
            let ticket = if attached_paths.is_empty() {
                None
            } else {
                Some(CapabilityTicket {
                    ticket_id: Uuid::new_v4().to_string(),
                    granted_paths: attached_paths,
                    read_only: true,
                    allow_network: false,
                    expires_at_unix: chrono::Utc::now().timestamp().max(0) as u64 + 1800,
                })
            };
            send_event(
                &mut stream,
                OrganismEvent::UserPrompt {
                    text,
                    attached_ticket: ticket,
                    image_paths: img_paths,
                    image_ocr_text: None,
                },
            )
            .await?;

            let reply = wait_for_message(&mut stream, Duration::from_secs(120), |m| {
                matches!(m, KernelMessage::AssistantMessage { .. })
            })
            .await?;
            if let Some(msg) = reply {
                print_kernel_msg(&msg, json_mode)?;
            } else {
                bail!("timed out waiting for AssistantMessage");
            }
        }

        "surf" => {
            let url = args.get(1).cloned();
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::TriggerSilentSurf { url }),
            )
            .await?;
            // Wait for completion SurfingStatus (active == false)
            let done = wait_for_message(&mut stream, Duration::from_secs(30), |m| {
                matches!(m, KernelMessage::SurfingStatus { active: false, .. })
            })
            .await?;
            if let Some(msg) = done {
                print_kernel_msg(&msg, json_mode)?;
            } else {
                println!("{{\"status\":\"surfing_started\"}}");
            }
        }

        "model" => {
            let provider = args
                .get(1)
                .cloned()
                .context("usage: petctl model <auto|grok-cli|opencode-go|openai|ollama|offline>")?;
            let mut model = None;
            let mut reasoning = None;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--model" {
                    model = args.get(i + 1).cloned();
                    i += 2;
                } else if args[i] == "--reasoning" {
                    reasoning = args.get(i + 1).cloned();
                    i += 2;
                } else {
                    i += 1;
                }
            }
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::SwitchLlmProvider {
                    provider,
                    model,
                    reasoning_effort: reasoning,
                }),
            )
            .await?;
            if let Some(msg) = wait_for_message(&mut stream, Duration::from_secs(5), |m| {
                matches!(m, KernelMessage::AssistantMessage { .. })
            })
            .await?
            {
                print_kernel_msg(&msg, json_mode)?;
            }
        }

        "feed" => {
            let item_id = args
                .get(1)
                .cloned()
                .context("usage: petctl feed <americano_coffee|hot_cocoa|heat_patch|snack>")?;
            send_event(&mut stream, OrganismEvent::ConsumableFed { item_id }).await?;
            if let Some(msg) = wait_for_message(&mut stream, Duration::from_secs(5), |m| {
                matches!(m, KernelMessage::AssistantMessage { .. })
            })
            .await?
            {
                print_kernel_msg(&msg, json_mode)?;
            }
        }

        "pet" => {
            let intensity: f32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
            send_event(&mut stream, OrganismEvent::UserPetted { intensity }).await?;
            println!("{{\"ok\":true,\"event\":\"user_petted\",\"intensity\":{intensity}}}");
        }

        "tip" => {
            let amount: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
            let message_id = args
                .get(2)
                .cloned()
                .unwrap_or_else(|| format!("cli-tip-{}", Uuid::new_v4()));
            send_event(
                &mut stream,
                OrganismEvent::UserTipped {
                    amount,
                    message_id: message_id.clone(),
                    excerpt: "CLI 投币打赏".to_string(),
                },
            )
            .await?;
            println!("{{\"ok\":true,\"event\":\"user_tipped\",\"amount\":{amount},\"message_id\":\"{message_id}\"}}");
        }

        "buy" => {
            let item_id = args
                .get(1)
                .cloned()
                .context("usage: petctl buy <white_rice|salmon_bowl|ramen_egg|hot_cocoa|dark_chocolate|warm_milk|heat_patch|americano_coffee|strawberry_cake|warm_blanket|coffee_corner|abyssal_crystal>")?;
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::BuyShopItem {
                    item_id: item_id.clone(),
                    autonomous: false,
                }),
            )
            .await?;
            println!("{{\"ok\":true,\"action\":\"buy_shop_item\",\"item_id\":\"{item_id}\"}}");
        }

        "hunger" => {
            let hunger: f32 = args
                .get(1)
                .and_then(|s| s.parse().ok())
                .context("usage: petctl hunger <0.0..1.0>")?;
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::SimulateHunger { hunger }),
            )
            .await?;
            println!("{{\"ok\":true,\"action\":\"simulate_hunger\",\"hunger\":{hunger}}}");
        }

        "sleep" => {
            send_event(&mut stream, OrganismEvent::Command(CommandAction::TriggerSleep)).await?;
            println!("{{\"ok\":true,\"action\":\"trigger_sleep\"}}");
        }

        "wake" => {
            send_event(&mut stream, OrganismEvent::Command(CommandAction::TriggerWake)).await?;
            println!("{{\"ok\":true,\"action\":\"trigger_wake\"}}");
        }

        "nudge" => {
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::TriggerProactiveChat),
            )
            .await?;
            if let Some(msg) = wait_for_message(&mut stream, Duration::from_secs(30), |m| {
                matches!(m, KernelMessage::AssistantMessage { .. })
            })
            .await?
            {
                print_kernel_msg(&msg, json_mode)?;
            }
        }

        "dream" => {
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::TriggerDreamAnalysis),
            )
            .await?;
            if let Some(msg) = wait_for_message(&mut stream, Duration::from_secs(90), |m| {
                matches!(m, KernelMessage::AssistantMessage { .. })
            })
            .await?
            {
                print_kernel_msg(&msg, json_mode)?;
            }
        }

        "hormone-day" => {
            let day: u32 = args
                .get(1)
                .and_then(|s| s.parse().ok())
                .context("usage: petctl hormone-day <1..28>")?;
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::SetHormoneDay { day }),
            )
            .await?;
            println!("{{\"ok\":true,\"hormone_day\":{day}}}");
        }

        "overtime" => {
            let hours: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
            let until = chrono::Utc::now().timestamp().max(0) as u64 + hours * 3600;
            send_event(
                &mut stream,
                OrganismEvent::ScheduleUpdated {
                    duty_windows: vec![],
                    overtime_until: Some(until),
                },
            )
            .await?;
            println!("{{\"ok\":true,\"overtime_until\":{until}}}");
        }

        "evolve" => {
            let target_crate = args
                .get(1)
                .cloned()
                .context("usage: petctl evolve <target_crate> <description>")?;
            let description = args[2..].join(" ");
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::TriggerEvolution {
                    target_crate,
                    description,
                }),
            )
            .await?;
            if let Some(msg) = wait_for_message(&mut stream, Duration::from_secs(15), |m| {
                matches!(m, KernelMessage::EvolutionStatus { .. })
            })
            .await?
            {
                print_kernel_msg(&msg, json_mode)?;
            }
        }

        "signoff" => {
            let request_id = args
                .get(1)
                .cloned()
                .context("usage: petctl signoff <request_id> <approve|reject>")?;
            let decision = args.get(2).map(String::as_str).unwrap_or("reject");
            let approved = matches!(decision, "approve" | "yes" | "true");
            write_frame(
                &mut stream,
                &IpcEnvelope::new(ShellMessage::SignOffDecision {
                    request_id: request_id.clone(),
                    approved,
                    note: Some("decided via petctl".to_string()),
                }),
            )
            .await?;
            println!("{{\"ok\":true,\"request_id\":\"{request_id}\",\"approved\":{approved}}}");
        }

        "remote" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("status");
            match sub {
                "on" | "enable" => {
                    let origin = args.get(2).cloned();
                    send_event(
                        &mut stream,
                        OrganismEvent::Command(CommandAction::SetRemoteControl {
                            enabled: true,
                            relay_origin: origin,
                        }),
                    )
                    .await?;
                    // Wait for ready/paired or connecting update
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
                    let mut last: Option<KernelMessage> = None;
                    while tokio::time::Instant::now() < deadline {
                        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
                        match wait_for_message(&mut stream, rem, |m| {
                            matches!(m, KernelMessage::RemoteStatus { .. })
                        })
                        .await?
                        {
                            Some(m) => {
                                let settled = matches!(
                                    &m,
                                    KernelMessage::RemoteStatus { status, .. }
                                        if status == "ready" || status == "paired" || status == "error"
                                );
                                last = Some(m);
                                if settled {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                    if let Some(m) = last {
                        print_kernel_msg(&m, json_mode)?;
                    }
                }
                "off" | "disable" => {
                    send_event(
                        &mut stream,
                        OrganismEvent::Command(CommandAction::SetRemoteControl {
                            enabled: false,
                            relay_origin: None,
                        }),
                    )
                    .await?;
                    if let Some(m) = wait_for_message(&mut stream, Duration::from_secs(4), |m| {
                        matches!(m, KernelMessage::RemoteStatus { enabled: false, .. })
                    })
                    .await?
                    {
                        print_kernel_msg(&m, json_mode)?;
                    }
                }
                "rotate" => {
                    send_event(
                        &mut stream,
                        OrganismEvent::Command(CommandAction::RotateRemoteRoom),
                    )
                    .await?;
                    if let Some(m) = wait_for_message(&mut stream, Duration::from_secs(5), |m| {
                        matches!(m, KernelMessage::RemoteStatus { .. })
                    })
                    .await?
                    {
                        print_kernel_msg(&m, json_mode)?;
                    }
                }
                _ => {
                    send_event(
                        &mut stream,
                        OrganismEvent::Command(CommandAction::QueryRemoteStatus),
                    )
                    .await?;
                    if let Some(m) = wait_for_message(&mut stream, Duration::from_secs(4), |m| {
                        matches!(m, KernelMessage::RemoteStatus { .. })
                    })
                    .await?
                    {
                        print_kernel_msg(&m, json_mode)?;
                    }
                }
            }
        }

        "situation" => {
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::QuerySituationState),
            )
            .await?;
            let mut got_sit = false;
            let mut got_media = false;
            let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
            while (!got_sit || !got_media) && tokio::time::Instant::now() < deadline {
                let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
                if let Ok(Ok(Some(env))) =
                    tokio::time::timeout(rem, read_frame::<_, IpcEnvelope<KernelMessage>>(&mut stream)).await
                {
                    match env.message {
                        KernelMessage::SituationStatus { .. } => {
                            got_sit = true;
                            print_kernel_msg(&env.message, json_mode)?;
                        }
                        KernelMessage::MediaCompanionStatus { .. } => {
                            got_media = true;
                            print_kernel_msg(&env.message, json_mode)?;
                        }
                        _ => {}
                    }
                } else {
                    break;
                }
            }
        }

        "media" => {
            let mode = args.get(1).map(String::as_str).unwrap_or("off").to_string();
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::SetMediaCompanion {
                    mode,
                    target_app: None,
                    source_title: None,
                    invited: true,
                }),
            )
            .await?;
            if let Some(m) = wait_for_message(&mut stream, Duration::from_secs(4), |m| {
                matches!(m, KernelMessage::MediaCompanionStatus { .. })
            })
            .await?
            {
                print_kernel_msg(&m, json_mode)?;
            }
        }

        "privacy" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("pause");
            let (paused, duration_secs, clear_cache) = match sub {
                "resume" | "off" => (false, None, false),
                "clear" => (false, None, true),
                _ => (true, Some(1800), true),
            };
            send_event(
                &mut stream,
                OrganismEvent::Command(CommandAction::SetPrivacyPause {
                    paused,
                    duration_secs,
                    clear_cache,
                }),
            )
            .await?;
            if let Some(m) = wait_for_message(&mut stream, Duration::from_secs(4), |m| {
                matches!(m, KernelMessage::SituationStatus { .. })
            })
            .await?
            {
                print_kernel_msg(&m, json_mode)?;
            }
        }

        "watch" => {
            while let Some(env) = read_frame::<_, IpcEnvelope<KernelMessage>>(&mut stream).await? {
                if json_mode {
                    println!("{}", serde_json::to_string(&env)?);
                } else {
                    print_kernel_msg(&env.message, false)?;
                }
            }
        }

        _ => print_usage(),
    }

    Ok(())
}

async fn send_event(stream: &mut UnixStream, event: OrganismEvent) -> Result<()> {
    write_frame(
        stream,
        &IpcEnvelope::new(ShellMessage::OrganismEvent { event }),
    )
    .await
}

async fn wait_for_message<F>(
    stream: &mut UnixStream,
    timeout: Duration,
    predicate: F,
) -> Result<Option<KernelMessage>>
where
    F: Fn(&KernelMessage) -> bool,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        match tokio::time::timeout(remaining, read_frame::<_, IpcEnvelope<KernelMessage>>(stream)).await {
            Ok(Ok(Some(env))) => {
                if predicate(&env.message) {
                    return Ok(Some(env.message));
                }
            }
            Ok(Ok(None)) => return Ok(None),
            Ok(Err(e)) => return Err(e),
            Err(_) => return Ok(None),
        }
    }
}

fn print_kernel_msg(msg: &KernelMessage, json_mode: bool) -> Result<()> {
    if json_mode {
        println!("{}", serde_json::to_string_pretty(msg)?);
        return Ok(());
    }
    match msg {
        KernelMessage::AssistantMessage {
            text,
            mood,
            tool_trace,
            image_paths,
            ..
        } => {
            println!("[{mood}] {text}");
            if !image_paths.is_empty() {
                println!("  images ({}): {}", image_paths.len(), image_paths.join(", "));
            }
            if !tool_trace.is_empty() {
                println!("  trace: {}", tool_trace.join(" · "));
            }
        }
        KernelMessage::SurfingStatus {
            active,
            paused,
            current_url,
            page_title,
            summary,
        } => {
            println!(
                "[surf active={active} paused={paused}] {:?} {:?} — {}",
                current_url,
                page_title,
                summary.as_deref().unwrap_or("")
            );
        }
        KernelMessage::EvolutionStatus {
            case_id,
            stage,
            target_crate,
            message,
        } => {
            println!("[evolve {case_id} {stage} {target_crate}] {message}");
        }
        KernelMessage::StreamEvent {
            kind,
            delta,
            provider,
            ..
        } => {
            println!("[stream:{kind} {:?}] {delta}", provider.as_deref().unwrap_or(""));
        }
        KernelMessage::StemNotice { level, message } => {
            println!("[stem:{level}] {message}");
        }
        KernelMessage::RemoteStatus {
            enabled,
            status,
            pair_url,
            relay,
            error,
        } => {
            println!("[remote enabled={enabled} status={status}] relay={relay}");
            if let Some(u) = pair_url {
                println!("  pair_url: {u}");
            }
            if let Some(e) = error {
                println!("  error: {e}");
            }
        }
        KernelMessage::MediaCompanionStatus {
            mode,
            invited_by_host,
            target_app,
            title,
            reason,
            ..
        } => {
            println!(
                "[media mode={mode} invited={invited_by_host}] app={:?} title={:?} — {reason}",
                target_app, title
            );
        }
        KernelMessage::SituationStatus {
            current_activity,
            inferred_goal,
            confidence,
            flow_depth,
            interruptibility,
            attention_budget_used_hour,
            attention_budget_limit_hour,
            privacy_paused_until,
            ..
        } => {
            println!(
                "[situation conf={:.0}% flow={:.0}% intr={:.0}% budget={}/{}] {} | goal={} | privacy_paused={}",
                confidence * 100.0,
                flow_depth * 100.0,
                interruptibility * 100.0,
                attention_budget_used_hour,
                attention_budget_limit_hour,
                current_activity,
                inferred_goal,
                privacy_paused_until.is_some()
            );
        }
        other => {
            println!("{}", serde_json::to_string(other)?);
        }
    }
    Ok(())
}
