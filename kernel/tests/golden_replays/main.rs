//! Ring 0 Locked Golden Regression Test Suite (`kernel/tests/golden_replays/main.rs`).
//! Enforced read-only inside `pet-crucible` so self-evolution surgeries cannot weaken regression checks.

use pet_brain::{BrainEngine, ChatMessage, LlmClient, ResolvedProvider};
use pet_endocrine::EndocrineEngine;
use pet_guard::{
    apfs_clone, generate_crucible_profile, generate_workbench_profile, is_ring0_protected_path,
    run_in_sandbox, CrucibleSandboxConfig, WorkbenchSandboxConfig,
};
use pet_limbs::{DreamForge, LimbSystem, SilentHeadlessBrowser};
use pet_memory::{MemoryMissDiagnosis, MemoryStore, WorkingMemory};
use pet_spine::{
    BloodBlackboard, CommandAction, HeadlessBrowserConfig, LifecyclePhase, LlmConfig, MockBody,
    NeuralBus, OrganismEvent, PetConfig, PetPaths, StateHandoffBundle, TimeWindow,
};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use uuid::Uuid;

fn temp_pet_paths(tag: &str) -> PetPaths {
    let dir = std::env::temp_dir().join(format!("cyberpet-test-{tag}-{}", Uuid::new_v4()));
    let paths = PetPaths::from_root(dir);
    paths.ensure_layout().expect("create temp pet layout");
    paths
}

#[test]
fn golden_endocrine_two_process_duty_hormone_and_diet() {
    let mut cfg = PetConfig::default();
    cfg.hormone_cycle.enabled = true;
    cfg.hormone_cycle.initial_day = 14; // Ovulatory peak

    let mut engine = EndocrineEngine::from_config(&cfg);
    let now = 1_764_480_000_u64;

    // 1. Ovulatory phase elevates stamina_cap above 100
    let snap_ov = engine.tick(1.0, now, &[]);
    assert_eq!(snap_ov.hormone_phase, "ovulatory");
    assert!(
        snap_ov.stamina_cap > 105.0,
        "ovulatory stamina_cap expected >105, got {}",
        snap_ov.stamina_cap
    );

    // 2. Switch to menstrual phase (day 2): stamina_cap drops 20-25% & pain tags appear
    let snap_men = engine.tick(
        1.0,
        now + 1,
        &[OrganismEvent::Command(CommandAction::SetHormoneDay { day: 2 })],
    );
    assert_eq!(snap_men.hormone_phase, "menstrual");
    assert!(
        snap_men.stamina_cap <= 82.0,
        "menstrual stamina_cap expected <=82, got {}",
        snap_men.stamina_cap
    );
    assert!(snap_men
        .somatic_tags
        .iter()
        .any(|t| t.contains("小腹坠胀微倦")));

    // 3. Feed hot cocoa -> soothes irritability and removes abdominal pain tag
    let snap_cocoa = engine.tick(
        1.0,
        now + 2,
        &[OrganismEvent::ConsumableFed {
            item_id: "hot_cocoa".to_string(),
        }],
    );
    assert!(snap_cocoa.irritability < snap_men.irritability);
    assert!(!snap_cocoa
        .somatic_tags
        .iter()
        .any(|t| t == "小腹坠胀微倦"));

    // 4. Exhaust ATP while on duty (overtime) -> stays awake with elevated cortisol instead of sleeping
    let snap_overtime = engine.tick(
        1.0,
        now + 3,
        &[
            OrganismEvent::ScheduleUpdated {
                duty_windows: vec![TimeWindow {
                    weekday: 0,
                    start_minute_of_day: 0,
                    end_minute_of_day: 1439,
                }],
                overtime_until: Some(now + 3600),
            },
            OrganismEvent::MetabolicBill {
                source_limb: "desktop_cua".to_string(),
                stamina_spent: 70.0,
                tokens_used: 4000,
                success: false,
                duration_ms: 900,
            },
        ],
    );
    assert!(snap_overtime.on_duty);
    assert!(
        snap_overtime.cortisol_stress > 0.25,
        "expected elevated overtime cortisol_stress > 0.25, got {}",
        snap_overtime.cortisol_stress
    );

    // 5. Feed americano coffee -> suppresses sleep_drive
    let sleep_before_coffee = snap_overtime.sleep_drive;
    let snap_coffee = engine.tick(
        1.0,
        now + 4,
        &[OrganismEvent::ConsumableFed {
            item_id: "americano_coffee".to_string(),
        }],
    );
    assert!(
        snap_coffee.sleep_drive < sleep_before_coffee
            || snap_coffee
                .somatic_tags
                .iter()
                .any(|t| t.contains("咖啡因"))
    );

    // 6. Force sleep then interrupt with UserPrompt -> 15 min sleep inertia (起床气)
    let snap_sleep = engine.tick(
        1.0,
        now + 5,
        &[OrganismEvent::Command(CommandAction::TriggerSleep)],
    );
    assert_eq!(snap_sleep.lifecycle_phase, LifecyclePhase::NremConsolidating);

    let snap_wake = engine.tick(
        1.0,
        now + 6,
        &[OrganismEvent::UserPrompt {
            text: "醒醒干活！".to_string(),
            attached_ticket: None,
            image_paths: Vec::new(),
            image_ocr_text: None,
        }],
    );
    assert_eq!(snap_wake.lifecycle_phase, LifecyclePhase::ActiveWork);
    assert!(snap_wake.sleep_inertia_secs >= 890);

    // 7. StateHandoffBundle round-trip preserves exact physiological state
    let (core_val, glands) = engine.export_states();
    let bundle = StateHandoffBundle {
        schema_version: 1,
        exported_at_unix: now + 6,
        endocrine_core: core_val,
        gland_states: glands,
        ..Default::default()
    };
    let json = serde_json::to_string(&bundle).expect("serialize handoff");
    let restored_bundle: StateHandoffBundle =
        serde_json::from_str(&json).expect("deserialize handoff");
    let mut engine2 = EndocrineEngine::from_config(&cfg);
    engine2.import_states(
        restored_bundle.endocrine_core,
        &restored_bundle.gland_states,
    );
    let snap2 = engine2.tick(0.0, now + 6, &[]);
    assert_eq!(snap2.hormone_phase, snap_wake.hormone_phase);
    assert!((snap2.stamina - snap_wake.stamina).abs() < 0.5);
}

#[test]
fn golden_4d_hybrid_memory_rrf_and_nrem_consolidation() {
    let store = MemoryStore::open_in_memory().expect("open in-memory db");

    store
        .upsert_semantic_fact(
            "preference",
            "Rust 错误处理",
            "宿主在二进制 crate 中偏好 anyhow，在库 crate 中偏好 thiserror，且禁用 unwrap()",
            1.0,
            None,
        )
        .unwrap();
    store
        .upsert_semantic_fact(
            "project",
            "Cyber-Pet",
            "采用 SwiftUI 躯壳 + Rust 多 Crate 守护进程，通过 stem.sock 通信",
            1.0,
            None,
        )
        .unwrap();

    let hits = store.search_semantic_facts("thiserror unwrap", 5).unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].subject, "Rust 错误处理");

    let hits_zh = store.search_semantic_facts("stem.sock SwiftUI", 5).unwrap();
    assert!(!hits_zh.is_empty());
    assert_eq!(hits_zh[0].subject, "Cyber-Pet");

    assert_eq!(
        store.diagnose_memory_miss("thiserror").unwrap(),
        MemoryMissDiagnosis::PresentInTopK
    );
    assert_eq!(
        store.diagnose_memory_miss("never_told_secret_xyz").unwrap(),
        MemoryMissDiagnosis::NotIngested
    );

    store
        .record_episode(
            "成功用 Wasmtime 把 Python 脚本提速 50 倍被主人猛夸",
            "full trace payload ...",
            0.92,
        )
        .unwrap();
    store
        .record_episode("发呆看了两秒桌面壁纸", "trivial trace", 0.15)
        .unwrap();

    let report = store.consolidate_nrem().unwrap();
    assert_eq!(report.processed_episodes, 2);
    assert_eq!(report.promoted_facts, 1);
    assert_eq!(report.folded_summaries, 1);

    let promoted = store.search_semantic_facts("Wasmtime 提速", 5).unwrap();
    assert!(!promoted.is_empty());
}

#[tokio::test]
async fn golden_ring0_guard_apfs_clone_and_seatbelt_policies() {
    let paths = temp_pet_paths("guard");

    assert!(is_ring0_protected_path("kernel/crates/pet-stem/src/main.rs"));
    assert!(is_ring0_protected_path("kernel/crates/pet-spine/src/ipc.rs"));
    assert!(is_ring0_protected_path("kernel/crates/pet-guard/src/seatbelt.rs"));
    assert!(is_ring0_protected_path("kernel/tests/golden_replays/main.rs"));
    assert!(!is_ring0_protected_path("kernel/crates/pet-memory/src/store.rs"));
    assert!(!is_ring0_protected_path("kernel/crates/pet-brain/src/brain.rs"));

    let src_file = paths.live_dir().join("sample.db");
    let dst_file = paths.crucible_cases_dir().join("shadow.db");
    std::fs::write(&src_file, b"cyber-pet-apfs-cow-payload").unwrap();
    let _method = apfs_clone(&src_file, &dst_file).expect("apfs_clone");
    assert_eq!(std::fs::read(&dst_file).unwrap(), b"cyber-pet-apfs-cow-payload");

    let run_dir = paths.workbench_runs_dir().join("test-run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let wb_profile = generate_workbench_profile(&WorkbenchSandboxConfig {
        paths: paths.clone(),
        run_dir: run_dir.clone(),
        repo_root: None,
        ticket: None,
        allow_network: false,
    });
    assert!(wb_profile.contains("(deny file-read* file-write*"));
    assert!(wb_profile.contains("(deny network-outbound)"));

    let denied_read = run_in_sandbox(
        &wb_profile,
        "/bin/cat",
        &[src_file.to_string_lossy().to_string()],
        &run_dir,
        &[],
        false,
    )
    .await
    .expect("run seatbelt read test");
    if denied_read.used_seatbelt {
        assert_ne!(
            denied_read.exit_code, 0,
            "Workbench Seatbelt MUST block reading live_dir!"
        );
    }

    let wt_dir = paths.crucible_cases_dir().join("wt");
    let locked_ring0 = wt_dir.join("kernel/crates/pet-stem");
    std::fs::create_dir_all(&locked_ring0).unwrap();
    let cr_profile = generate_crucible_profile(&CrucibleSandboxConfig {
        paths: paths.clone(),
        case_dir: paths.crucible_cases_dir(),
        worktree_dir: wt_dir.clone(),
        allow_network: false,
    });
    assert!(cr_profile.contains("pet-stem"));
    assert!(cr_profile.contains("golden_replays"));

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_dreamforge_script_trace_to_real_wasmtime_promotion() {
    let paths = temp_pet_paths("forge");
    let store = MemoryStore::open(&paths.memory_db()).unwrap();
    let forge = DreamForge::new(paths.clone(), store.clone(), None).unwrap();

    let py_code = r#"
import json, sys
data = json.loads(sys.argv[1])
print(json.dumps({"doubled": int(data["n"]) * 2}, separators=(",", ":")))
"#;
    forge
        .register_draft_script("double_num", "Doubles an integer input", "python", py_code, "{}")
        .unwrap();

    for n in [3, 21, 50] {
        let res = forge
            .run_tool("double_num", &serde_json::json!({"n": n}), None)
            .await
            .expect("run python draft script");
        assert!(res.success, "python stderr: {}", res.stderr);
        assert_eq!(res.stdout.trim(), format!("{{\"doubled\":{}}}", n * 2));
    }

    let cands = store.dreamforge_candidates(3).unwrap();
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].name, "double_num");

    let rust_wasm_src = r#"
#[no_mangle]
pub extern "C" fn alloc(len: i32) -> i32 {
    let mut buf: Vec<u8> = Vec::with_capacity(len as usize);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr as i32
}

#[no_mangle]
pub extern "C" fn run(ptr: i32, len: i32) -> i64 {
    let input = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let s = std::str::from_utf8(input).unwrap_or("");
    let n: i64 = s
        .split("\"n\":")
        .nth(1)
        .map(|tail| {
            tail.trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect::<String>()
        })
        .and_then(|num| num.parse::<i64>().ok())
        .unwrap_or(0);
    let out = format!("{{\"doubled\":{}}}", n * 2);
    let bytes = out.into_bytes();
    let out_len = bytes.len() as u64;
    let out_ptr = bytes.as_ptr() as u64;
    std::mem::forget(bytes);
    ((out_ptr << 32) | (out_len & 0xffff_ffff)) as i64
}
"#;

    let report = forge
        .forge_rust_to_wasm("double_num", rust_wasm_src)
        .await
        .expect("forge rust to wasm");
    assert!(report.upgraded, "DreamForge report: {}", report.message);
    assert_eq!(report.traces_checked, 3);
    assert_eq!(report.traces_matched, 3);

    let wasm_res = forge
        .run_tool("double_num", &serde_json::json!({"n": 100}), None)
        .await
        .expect("run promoted wasm tool");
    assert!(wasm_res.success);
    assert_eq!(wasm_res.limb_name, "dream_forge_wasm");
    assert_eq!(wasm_res.stdout.trim(), "{\"doubled\":200}");
    assert!((wasm_res.stamina_cost - 0.4).abs() < 0.01);

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_headless_browser_privacy_guard_and_silent_cdp_browsing() {
    let paths = temp_pet_paths("browser");
    let cfg = HeadlessBrowserConfig::default();

    let guarded = SilentHeadlessBrowser::new(paths.clone(), cfg.clone());
    assert!(guarded.validate_url("file:///etc/passwd").is_err());
    assert!(guarded.validate_url("https://my.1password.com/vault").is_err());
    assert!(guarded.validate_url("http://169.254.169.254/latest/meta-data").is_err());
    assert!(guarded.validate_url("https://news.ycombinator.com/").is_ok());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        for _ in 0..4 {
            if let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let body = r#"<!doctype html><html><head><title>Cyber-Pet Silent Surf Test</title></head><body><h1>Hello From Headless Viewport</h1><p id="dyn">Static</p><a href="https://blog.rust-lang.org/">Rust Official Blog Updates</a><script>document.getElementById('dyn').innerText = 'JS_HYDRATED_OK';</script></body></html>"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        }
    });

    let browser = SilentHeadlessBrowser::new(paths.clone(), cfg).with_allow_loopback(true);
    let url = format!("http://127.0.0.1:{port}/");
    let digest = browser
        .navigate_and_extract(&url)
        .await
        .expect("silent headless navigate");

    assert_eq!(digest.title, "Cyber-Pet Silent Surf Test");
    assert!(digest.text_excerpt.contains("Hello From Headless Viewport"));
    if digest.backend == "cdp_headless_chrome" {
        assert!(
            digest.text_excerpt.contains("JS_HYDRATED_OK"),
            "Expected live CDP JS execution, got: {}",
            digest.text_excerpt
        );
    }
    assert!(!digest.links.is_empty());

    browser.shutdown().await;
    server.abort();
    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_brain_nociceptor_and_memory_integration() {
    let paths = temp_pet_paths("brain");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();

    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(64);
    let mut pain_rx = bus.subscribe_normal();
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let brain = BrainEngine::new(
        cfg,
        blackboard,
        bus,
        memory.clone(),
        working,
        limbs,
        body,
    );

    let r1 = brain
        .handle_user_prompt("记住我喜欢用 uv 跑 Python 脚本", None)
        .await
        .unwrap();
    assert!(r1.tool_trace.iter().any(|t| t == "memory.upsert_semantic_fact"));

    let r2 = brain
        .handle_user_prompt("我喜欢用什么跑 Python？", None)
        .await
        .unwrap();
    assert!(r2.text.contains("uv"));

    let r3 = brain
        .handle_user_prompt("我之前说过量子烤面包机配置你怎么又忘了", None)
        .await
        .unwrap();
    assert!(r3.text.contains("痛觉探针"));

    let mut saw_pain = false;
    while let Ok(pe) = pain_rx.try_recv() {
        if matches!(pe.event, OrganismEvent::PainSignal { .. }) {
            saw_pain = true;
        }
    }
    assert!(saw_pain, "Expected Nociceptor to emit PainSignal onto NeuralBus");

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_llm_grok_and_opencode_deepseek_v41_flash_providers() {
    // 1. Verify Grok CLI provider resolution (matches chatcoc: grok-4.7-build-fast, reasoning_effort=low)
    let mut grok_cfg = LlmConfig::default();
    grok_cfg.provider = "grok-cli".to_string();
    let grok_client = LlmClient::new(grok_cfg.clone());
    assert_eq!(
        grok_client.resolve_provider(&grok_cfg, false),
        ResolvedProvider::GrokCli {
            model: "grok-4.7-build-fast".to_string(),
            reasoning_effort: Some("low".to_string()),
        }
    );

    // 2. Verify OpenCode Go DeepSeek V4.1 Flash resolution (reasoning_effort=none)
    let mut oc_cfg = LlmConfig::default();
    oc_cfg.provider = "opencode-go".to_string();
    oc_cfg.opencode_api_key = "test-opencode-key".to_string();
    let oc_client = LlmClient::new(oc_cfg.clone());
    assert_eq!(
        oc_client.resolve_provider(&oc_cfg, false),
        ResolvedProvider::OpenCodeGo {
            model: "deepseek-v4.1-flash".to_string(),
            reasoning_effort: Some("none".to_string()),
            api_key: "test-opencode-key".to_string(),
        }
    );

    // 3. Verify live provider hot-switching (grok <-> opencode-go)
    let r = grok_client.switch_provider("deepseek", None, None);
    assert!(r.active_provider.contains("opencode-go"));
    assert!(r.active_provider.contains("deepseek-v4.1-flash"));

    // 4. Verify SSE streaming chat completion parsing (no temperature/top_p sent!) against local mock SSE server
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let sse_server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut req_buf = vec![0u8; 4096];
            let n = sock.read(&mut req_buf).await.unwrap_or(0);
            let req_text = String::from_utf8_lossy(&req_buf[..n]);
            assert!(!req_text.contains("\"temperature\""));
            assert!(!req_text.contains("\"top_p\""));
            assert!(req_text.contains("\"stream\":true"));
            assert!(req_text.contains("\"reasoning_effort\":\"none\""));

            let sse_body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"，我是 DeepSeek V4.1 Flash!\"}}],\"usage\":{\"total_tokens\":42}}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let mut mock_cfg = LlmConfig::default();
    mock_cfg.provider = "ollama".to_string();
    mock_cfg.base_url = format!("http://127.0.0.1:{port}/v1");
    mock_cfg.model = "deepseek-v4.1-flash".to_string();
    mock_cfg.reasoning_effort = "none".to_string();

    let sse_client = LlmClient::new(mock_cfg);
    let comp = sse_client
        .complete(
            &[ChatMessage {
                role: "user".to_string(),
                content: "hi".to_string(),
            }],
            false,
        )
        .await
        .expect("sse complete")
        .expect("non-empty completion");

    assert_eq!(comp.content, "你好，我是 DeepSeek V4.1 Flash!");
    assert_eq!(comp.tokens_used, 42);
    sse_server.await.unwrap();

    // 5. Verify OpenAI-compatible config resolution (custom base URL + API key + default omitted reasoning_effort)
    let mut oa_cfg = LlmConfig::default();
    oa_cfg.provider = "openai-compat".to_string();
    oa_cfg.openai_base_url = "https://aiservice.jellytoken.com/v1".to_string();
    oa_cfg.openai_api_key = "test-openai-compat-key".to_string();
    oa_cfg.openai_model = "qwen-plus".to_string();
    let oa_client = LlmClient::new(oa_cfg.clone());
    assert_eq!(
        oa_client.resolve_provider(&oa_cfg, false),
        ResolvedProvider::OpenAiCompat {
            base_url: "https://aiservice.jellytoken.com/v1".to_string(),
            api_key: "test-openai-compat-key".to_string(),
            model: "qwen-plus".to_string(),
            reasoning_effort: None,
        }
    );
    let oa_readiness = oa_client.readiness();
    assert!(oa_readiness.openai_compat_ready);
    assert!(oa_readiness.active_provider.contains("openai-compat (qwen-plus)"));

    // 6. Verify PetConfig with [llm] openai_* and [tts] JellyToken fields loads cleanly from TOML
    let sample_toml = r#"
[llm]
provider = "openai-compat"
openai_base_url = "https://aiservice.jellytoken.com/v1"
openai_api_key = "test-key"
openai_model = "qwen-plus"
openai_reasoning = ""

[tts]
enabled = true
model_key = "qwen-audio-3.1-tts-flash"
voice_ref = "voice://v_test123"
speed = 1.05
pitch = 1.04
"#;
    let tmp_cfg = temp_pet_paths("openai-tts-cfg").config_file();
    std::fs::write(&tmp_cfg, sample_toml).expect("write temp config.toml");
    let parsed = PetConfig::load_or_default(&tmp_cfg);
    assert_eq!(parsed.llm.provider, "openai-compat");
    assert_eq!(parsed.llm.openai_model, "qwen-plus");
    assert!(parsed.tts.enabled);
    assert_eq!(parsed.tts.model_key, "qwen-audio-3.1-tts-flash");
    assert_eq!(parsed.tts.voice_ref, "voice://v_test123");
}

#[tokio::test]
async fn golden_three_ring_epistemic_curiosity_and_sse_streaming() {
    use pet_brain::{BrainEngine, CuriosityRing};
    use pet_spine::KernelMessage;

    let paths = temp_pet_paths("curiosity");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();

    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(64);
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let brain = BrainEngine::new(
        cfg,
        blackboard,
        bus,
        memory.clone(),
        working,
        limbs,
        body.clone(),
    );

    // 1. Newborn organism MUST explore Ring 1 (Self) first!
    let s0 = brain.curiosity.evaluate_uncertainty();
    assert_eq!(s0.next_ring, CuriosityRing::SelfIntrospection);
    brain.curiosity.explore_self().await.unwrap();

    // 2. Once Self is known, highest information gain MUST shift to Ring 2 (Host & Habitat)!
    let s1 = brain.curiosity.evaluate_uncertainty();
    assert_eq!(s1.next_ring, CuriosityRing::HostAndHabitat);
    brain.curiosity.explore_host_and_habitat().await.unwrap();

    // 3. Only AFTER knowing Self & Family/Host does curiosity unlock Ring 3 (External Web)!
    let s2 = brain.curiosity.evaluate_uncertainty();
    assert_eq!(s2.next_ring, CuriosityRing::ExternalWorldWeb);

    // 4. User prompt emits real-time StreamEvent (thinking_start -> text_delta -> done)
    let _ = brain.handle_user_prompt("你好大肥鱼", None).await.unwrap();
    let msgs = body.messages();
    let saw_thinking = msgs.iter().any(|m| matches!(m, KernelMessage::StreamEvent { kind, .. } if kind == "thinking_start"));
    let saw_delta = msgs.iter().any(|m| matches!(m, KernelMessage::StreamEvent { kind, .. } if kind == "text_delta"));
    let saw_done = msgs.iter().any(|m| matches!(m, KernelMessage::StreamEvent { kind, .. } if kind == "done"));
    assert!(saw_thinking && saw_delta && saw_done, "Expected full StreamEvent lifecycle");

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[test]
fn golden_chinese_host_recall_and_sqlite_knowledge_graph() {
    let store = MemoryStore::open_in_memory().expect("open in-memory db");

    // 1. Store self + host occupation facts and verify short unspaced Chinese query "我是做什么的" recalls host!
    store
        .upsert_semantic_fact(
            "self_identity",
            "我是谁",
            "我是蓝色大肥鱼，桌面仿生数字生命体。",
            1.0,
            None,
        )
        .unwrap();
    store
        .upsert_semantic_fact(
            "identity",
            "我的主人与职业方向",
            "我的主人叫「haoli」，主要是 AI Agent / Rust 系统工程师，主力打造 chatcoc 与 Cyber-Pet。",
            0.98,
            None,
        )
        .unwrap();

    let hits = store.search_semantic_facts("我是做什么的", 5).unwrap();
    assert!(!hits.is_empty(), "Expected Chinese occupation query to return hits");
    assert!(
        hits.iter().any(|f| f.category == "identity" && f.content.contains("haoli")),
        "Expected host identity fact in top-5 for '我是做什么的', got: {hits:?}"
    );

    let core = store.list_core_persona_facts(10).unwrap();
    assert!(core.iter().any(|f| f.category == "identity"));
    assert!(core.iter().any(|f| f.category == "self_identity"));

    // 2. Verify SQLite Knowledge Graph 2-hop expansion + dangling knowledge hole detection + external entropy
    store
        .upsert_kg_entity("haoli", "host", "host", "主人：AI Agent 与 Rust 开发者", 0.96)
        .unwrap();
    store
        .upsert_kg_entity("chatcoc", "project", "host", "Rust AI TRPG Keeper 引擎", 0.94)
        .unwrap();
    store
        .upsert_kg_entity("Rust", "tech_stack", "host", "系统级编程语言", 0.92)
        .unwrap();
    store
        .upsert_kg_edge("haoli", "develops", "chatcoc", "host", 0.95, "工作区 README")
        .unwrap();
    store
        .upsert_kg_edge("chatcoc", "built_with", "Rust", "host", 0.90, "Cargo.toml")
        .unwrap();
    // Dangling target -> should be flagged as a structural Knowledge Hole!
    store
        .upsert_kg_edge("大肥鱼", "curious_about", "深海声学", "external_web", 0.85, "独立好奇种子")
        .unwrap();

    let sub = store.expand_kg_subgraph("haoli 的项目", 10).unwrap();
    assert!(
        sub.iter().any(|e| e.src_name == "haoli" && e.dst_name == "chatcoc"),
        "Expected 1-hop edge haoli->chatcoc"
    );
    assert!(
        sub.iter().any(|e| e.src_name == "chatcoc" && e.dst_name == "Rust"),
        "Expected 2-hop edge chatcoc->Rust"
    );

    let holes = store.list_knowledge_holes(5).unwrap();
    assert!(
        holes.iter().any(|h| h.entity_name == "深海声学"),
        "Expected dangling KG target '深海声学' in knowledge holes, got: {holes:?}"
    );

    let ext_before = store.external_entropy_ratio().unwrap();
    store
        .upsert_kg_entity("深海声学", "external_topic", "external_web", "鲸歌低频传播机制", 0.88)
        .unwrap();
    store
        .upsert_semantic_fact("personal_interest", "网上新发现：鲸歌", "座头鲸歌声具有跨海盆文化传播现象", 0.9, None)
        .unwrap();
    let ext_after = store.external_entropy_ratio().unwrap();
    assert!(
        ext_after > ext_before,
        "Expected external_entropy_ratio to rise after external foraging ({ext_before} -> {ext_after})"
    );
}

#[test]
fn golden_subjective_affect_lovheim_and_anti_mirror_autonomy() {
    let cfg = PetConfig::default();
    let mut engine = EndocrineEngine::from_config(&cfg);
    let now = 1_764_500_000_u64;

    let base = engine.tick(1.0, now, &[]);
    assert!(!base.lovheim_affect.is_empty());

    // 4 consecutive host-only turns must raise autonomy_drive (anti-echo-chamber homeostasis)
    let mut snap = base.clone();
    for i in 1..=4 {
        snap = engine.tick(
            1.0,
            now + i,
            &[OrganismEvent::UserPrompt {
                text: format!("你觉得我第 {i} 个想法对吧？"),
                attached_ticket: None,
                image_paths: Vec::new(),
                image_ocr_text: None,
            }],
        );
    }
    assert!(
        snap.autonomy_drive > base.autonomy_drive,
        "Expected autonomy_drive to rise after consecutive host-only turns ({} -> {})",
        base.autonomy_drive,
        snap.autonomy_drive
    );

    // Independent external web foraging refreshes autonomy pressure & rewards SEEKING dopamine
    let after_forage = engine.tick(
        1.0,
        now + 5,
        &[OrganismEvent::MetabolicBill {
            source_limb: "headless_browser".to_string(),
            stamina_spent: 1.5,
            tokens_used: 0,
            success: true,
            duration_ms: 950,
        }],
    );
    assert!(after_forage.autonomy_drive < snap.autonomy_drive);
    assert!(after_forage.dopamine_seeking > snap.dopamine_seeking);
}

#[tokio::test]
async fn golden_jev_system1_parallel_triage_and_status_query() {
    use pet_brain::JevClient;
    use pet_spine::KernelMessage;

    // 1. Mock TypeSafe Jev System-1 endpoint verifying exact wire format
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut req_buf = vec![0u8; 8192];
            let n = sock.read(&mut req_buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            assert!(req.contains("Authorization: Bearer test-jev-key") || req.contains("authorization: Bearer test-jev-key"));
            assert!(req.contains("\"jev-1.13.0\""));
            assert!(req.contains("\"sycophancy_risk\""));

            let body = r#"{
              "model": "jev-1.13.0",
              "usage": { "input_tokens": 180 },
              "answers": {
                "complexity": { "type": "choice", "choice": "quick_banter", "confidence": 0.92, "probabilities": { "quick_banter": 0.92, "deep_reasoning": 0.08 } },
                "emotion": { "type": "choice", "choice": "eating_happy", "confidence": 0.89, "probabilities": { "eating_happy": 0.89 } },
                "intent": { "type": "choice", "choice": "host_profile_query", "confidence": 0.95, "probabilities": { "host_profile_query": 0.95 } },
                "sycophancy_risk": { "type": "noul", "noul": 0.81 }
              }
            }"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let mut llm_cfg = LlmConfig::default();
    llm_cfg.jev_api_key = "test-jev-key".to_string();
    llm_cfg.jev_model = "jev-1.13.0".to_string();
    let jev = JevClient::from_llm_config(&llm_cfg).with_endpoint(format!("http://127.0.0.1:{port}/v1/systemone"));
    assert!(jev.is_ready());

    let triage = jev
        .triage_user_turn("你知道我是做什么的吧？夸夸我", "愉悦与沉浸", 0.65)
        .await;
    assert!(triage.used_remote_jev);
    assert_eq!(triage.complexity, "quick_banter");
    assert_eq!(triage.instant_mood, "eating_happy");
    assert_eq!(triage.intent, "host_profile_query");
    assert!(triage.sycophancy_risk > 0.75);
    server.await.unwrap();

    // 2. Single-click QueryCurrentStatus emits live activity + Lövheim mood bubble
    let paths = temp_pet_paths("status-query");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();
    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(32);
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let brain = BrainEngine::new(
        cfg,
        blackboard,
        bus,
        memory,
        Arc::new(Mutex::new(WorkingMemory::default())),
        limbs,
        body.clone(),
    );
    brain.set_activity("正在整理知识图谱里的深海鲸歌笔记");
    brain.handle_query_current_status().await;

    let msgs = body.messages();
    assert!(msgs.iter().any(|m| matches!(
        m,
        KernelMessage::StreamEvent { kind, delta, .. }
            if kind == "activity" && delta.contains("深海鲸歌笔记") && delta.contains("心境")
    )));

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_conversational_schedule_and_proactive_companion() {
    use pet_brain::parse_conversational_schedule;
    use pet_spine::KernelMessage;

    // 1. Natural Chinese schedule parsing ("朝十晚七", "10点上班7点半下班", "今晚加班两小时", "今天放假")
    let now = 1_764_520_000_u64;
    let (wins, ot, summary, hours) =
        parse_conversational_schedule("我以后改成朝十晚七上班啦", now).expect("parse 朝十晚七");
    assert_eq!(wins.len(), 5);
    assert_eq!(wins[0].start_minute_of_day, 10 * 60);
    assert_eq!(wins[0].end_minute_of_day, 19 * 60);
    assert!(ot.is_none());
    assert_eq!(hours, Some((10, 0, 19, 0)));
    assert!(summary.contains("10:00"));

    let (_, ot2, sum2, _) =
        parse_conversational_schedule("今晚可能要加班两小时", now).expect("parse overtime");
    assert_eq!(ot2, Some(now + 7200));
    assert!(sum2.contains("2 小时"));

    let (_, ot3, sum3, _) =
        parse_conversational_schedule("今天放假不上班啦", now).expect("parse day off");
    assert!(ot3.is_none());
    assert!(sum3.contains("放假"));

    // 2. Proactive companion reach-out emits speech bubble + stores into WorkingMemory
    let paths = temp_pet_paths("proactive");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();
    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(32);
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let brain = BrainEngine::new(
        cfg,
        blackboard,
        bus,
        memory,
        working.clone(),
        limbs,
        body.clone(),
    );

    let opener = brain
        .maybe_initiate_proactive_chat(true)
        .await
        .expect("proactive opener");
    assert!(!opener.trim().is_empty());
    assert!(body.messages().iter().any(|m| matches!(
        m,
        KernelMessage::StreamEvent { kind, provider, .. }
            if kind == "text_delta" && provider.as_deref() == Some("proactive")
    )));
    assert!(working.lock().await.recent(2).iter().any(|e| e.source == "assistant"));

    // 3. Adaptive Communication Attunement: eager chat raises receptivity, curt/quiet lowers it!
    let r_base = brain.chat_receptivity();
    let r_eager = brain.update_chat_receptivity("eager_to_chat", true);
    assert!(r_eager > r_base, "Expected eager chat to raise receptivity ({r_base} -> {r_eager})");
    let r_quiet = brain.update_chat_receptivity("wants_quiet", false);
    assert!(r_quiet < 0.35, "Expected wants_quiet to sharply lower receptivity, got {r_quiet}");

    // 4. Expressive mood inference triggers grumpy puffed-cheek sprite when teased/annoyed!
    assert_eq!(
        pet_brain::infer_reply_emotion("你真傻", "哎哟，一上来就被骂了？😤 我哪儿傻了", "active_happy"),
        "grumpy_tired"
    );
    assert_eq!(
        pet_brain::infer_reply_emotion("请你吃白米饭", "嘿嘿最爱干饭啦 🍚", "active_happy"),
        "eating_happy"
    );

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_weighted_curiosity_sandbox_tool_forging_and_rem_dream() {
    use pet_memory::HostArtifactRecord;

    let paths = temp_pet_paths("dream-study");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();

    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(64);
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let brain = BrainEngine::new(
        cfg,
        blackboard.clone(),
        bus,
        memory.clone(),
        working,
        limbs,
        body,
    );

    // 1. Seed 3 host study files (biology note, Cryo-ET note, and generic README) inside temp workspace
    let notes_dir = paths.root.join("host_notes");
    std::fs::create_dir_all(&notes_dir).unwrap();
    let f_bio = notes_dir.join("fibroblast_skin_notes.md");
    let f_cryo = notes_dir.join("cryoet_subtomogram.md");
    let f_misc = notes_dir.join("misc_memo.md");
    std::fs::write(&f_bio, "# Fibroblast Heterogeneity in Skin\nSingle-cell transcriptomics reveals distinct dermal fibroblast lineages during wound healing.").unwrap();
    std::fs::write(&f_cryo, "# Cryo-ET Subtomogram Averaging\nHigh-resolution in situ cellular tomography using motion correction and 3D CTF refinement.").unwrap();
    std::fs::write(&f_misc, "# Shopping Memo\nBuy milk and notebooks.").unwrap();

    for (p, kind, title, domain) in [
        (&f_bio, "research_note_md", "Fibroblast Skin Notes", "biology"),
        (&f_cryo, "research_note_md", "Cryo-ET Subtomogram Notes", "cryo_em"),
        (&f_misc, "code_project", "Misc Memo", "general_research"),
    ] {
        memory
            .upsert_host_artifact(&HostArtifactRecord {
                path: p.to_string_lossy().to_string(),
                kind: kind.to_string(),
                title: title.to_string(),
                domain: domain.to_string(),
                mtime_unix: 1_764_500_000,
                size_bytes: 120,
                excerpt: String::new(),
                summary: String::new(),
                analyzed_stage: 0,
                updated_at: 0,
            })
            .unwrap();
    }

    // 2. Subjective weighted curiosity MUST score biology/Cryo-ET higher than generic shopping memo!
    let snap = blackboard.latest();
    let top = brain
        .dream_study
        .pick_weighted_host_target(&snap)
        .expect("should pick highest-weighted host artifact");
    assert!(
        top.artifact.domain == "biology" || top.artifact.domain == "cryo_em",
        "Expected biology/cryo_em to outscore generic memo, got {:?}",
        top.artifact.domain
    );
    assert!(top.needs_new_tool, "Should detect missing markdown reader tool before forging");

    // 3. Study all 3 artifacts -> 1st invents `inspect_markdown_file` inside Seatbelt DreamForge,
    //    2nd & 3rd reuse it and accumulate 3 daytime golden traces!
    let mut invented_count = 0usize;
    for _ in 0..3 {
        let cand = brain
            .dream_study
            .pick_weighted_host_target(&snap)
            .expect("next unstudied artifact");
        let out = brain
            .dream_study
            .study_artifact_with_sandbox_tool(&cand.artifact, "haoli")
            .await
            .expect("sandbox tool study");
        assert_eq!(out.tool_used, "inspect_markdown_file");
        if out.invented_new_tool {
            invented_count += 1;
        }
    }
    assert_eq!(invented_count, 1, "Should invent the sandbox tool ONCE and reuse it thereafter");

    // Verify FTS5 host artifact search + tool call count & golden traces
    let found = memory.search_host_artifacts("Fibroblast", 5).unwrap();
    assert!(!found.is_empty(), "Expected FTS5 search to find Fibroblast note");
    let tool_before = memory
        .get_tool_by_name("inspect_markdown_file")
        .unwrap()
        .expect("self-invented tool must be registered");
    assert_eq!(tool_before.active_tier, "draft_script");
    assert_eq!(tool_before.call_count, 3);
    assert_eq!(memory.list_golden_traces(&tool_before.tool_id).unwrap().len(), 3);

    // 4. REM Dream Cycle upgrades hot tool (`draft_script` -> native `compiled_rust` with auto unit-tests +
    //    100% Seatbelt golden trace replay + full build leftover cleanup!) & synthesizes artifacts (`stage 1 -> 2`)!
    let dream = brain.run_rem_dream_study().await.expect("run REM dream study");
    assert!(
        !dream.tools_upgraded.is_empty(),
        "Expected REM DreamForge to upgrade frequently-used `inspect_markdown_file`"
    );
    assert_eq!(dream.artifacts_synthesized, 3);
    assert!(!dream.dream_insight.is_empty());

    let tool_after = memory
        .get_tool_by_name("inspect_markdown_file")
        .unwrap()
        .unwrap();
    assert_eq!(
        tool_after.active_tier, "compiled_rust",
        "Expected REM DreamForge to forge `inspect_markdown_file` into a native stripped Rust binary!"
    );
    assert!(
        tool_after.stamina_cost <= 0.65 && tool_after.stamina_cost < tool_before.stamina_cost,
        "Expected native Rust tool to have drastically lower ATP cost, got {}",
        tool_after.stamina_cost
    );

    // 5. Verify ZERO Rust build leftover directories (`forge_rust_*`, `target/`, `wasm_src/`) remain on disk!
    for entry in std::fs::read_dir(paths.workbench_runs_dir()).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        assert!(
            !name.starts_with("forge_rust_") && !name.starts_with("forge_wasm_"),
            "Stale Rust build leftover found in workbench/runs: {name}"
        );
    }
    let tool_dir = paths.workbench_tools_dir().join("inspect_markdown_file");
    assert!(!tool_dir.join("target").exists(), "target/ leftover must be cleaned up!");

    // 6. Execute the promoted native Rust binary inside Seatbelt on a fresh 4th file to prove it works live!
    let f_new = notes_dir.join("ultrathin_sections.md");
    std::fs::write(
        &f_new,
        "# Ultrathin Cryo Sections\nCryo-EM lamella preparation via FIB milling for cellular structural biology.",
    )
    .unwrap();
    let now_u = chrono::Utc::now().timestamp().max(0) as u64;
    let live_res = brain
        .dream_study
        .study_artifact_with_sandbox_tool(
            &HostArtifactRecord {
                path: f_new.to_string_lossy().to_string(),
                kind: "research_note_md".to_string(),
                title: "Ultrathin Cryo Sections".to_string(),
                domain: "cryo_em".to_string(),
                mtime_unix: now_u as i64,
                size_bytes: 110,
                excerpt: String::new(),
                summary: String::new(),
                analyzed_stage: 0,
                updated_at: 0,
            },
            "haoli",
        )
        .await
        .expect("promoted native Rust binary must run cleanly inside Seatbelt!");
    assert!(!live_res.invented_new_tool);
    assert!(live_res.artifact_title.contains("Ultrathin Cryo Sections"));

    let (total, indexed, dreamed) = memory.host_artifact_stats().unwrap();
    assert_eq!((total, indexed, dreamed), (3, 3, 3));

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_100_expressions_and_activity_ledger_consistency() {
    use pet_brain::{all_100_expression_ids, is_valid_expression_id, BrainEngine, ExpressionPicker};

    // 1. Catalog must contain exactly 100 distinct, non-empty canonical expression IDs
    let all = all_100_expression_ids();
    assert_eq!(all.len(), 100, "Expected exactly 100 canonical expression IDs");
    let unique: std::collections::HashSet<&str> = all.iter().copied().collect();
    assert_eq!(unique.len(), 100, "All 100 expression IDs must be unique");

    // 2. Contextual selection across domains + anti-repetition
    let picker = ExpressionPicker::new();
    let snap = pet_spine::ModulatorSnapshot::default();
    let e_cryo = picker.pick_instant_dialog("帮我看看冷冻电镜 Cryo-ET 的断层图", "science", &snap);
    assert!(e_cryo.starts_with("sci_"), "Cryo-ET prompt should pick science expression, got {e_cryo}");
    let e_trpg = picker.pick_instant_dialog("今晚继续用 chatcoc 跑团丢骰子！", "playful", &snap);
    assert_eq!(e_trpg, "play_dice");
    let e_grump = picker.pick_instant_dialog("你个笨蛋傻鱼", "grumpy", &snap);
    assert!(e_grump.starts_with("grump_"), "Teasing prompt should pick grumpy expression, got {e_grump}");
    let e_grump2 = picker.pick_instant_dialog("你个笨蛋傻鱼", "grumpy", &snap);
    assert!(e_grump2.starts_with("grump_") && e_grump2 != e_grump, "Anti-repetition should vary poses: {e_grump} vs {e_grump2}");
    let e_rice = picker.pick_instant_dialog("给你盛一碗香喷喷白米饭", "foodie", &snap);
    assert!(e_rice.starts_with("food_"), "Rice prompt should pick foodie expression, got {e_rice}");
    assert!(is_valid_expression_id(&e_cryo) && is_valid_expression_id(&e_rice));

    // 3. Activity ledger consistency: asking "你在做什么" MUST NOT overwrite DaFeiYu's real just-performed activity!
    let paths = temp_pet_paths("activity_ledger");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();
    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(32);
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let brain = BrainEngine::new(cfg, blackboard, bus, memory, working, limbs, body);

    let real_bubble = "📖 刚用 `inspect_pdf_file` 细读了你的「Yi2024-Mapping-of-indivi」，把新概念连进图谱里等做梦慢慢琢磨~";
    brain.record_real_activity(
        "study_paper",
        real_bubble,
        "完整标题：《Yi2024-Mapping-of-individual-fibroblasts》",
        Some(real_bubble.to_string()),
    );

    let reply = brain.handle_user_prompt("你在做什么？", None).await.unwrap();
    assert!(is_valid_expression_id(&reply.mood), "Reply mood should be a valid 100-catalog expression, got {}", reply.mood);
    assert_eq!(
        brain.current_activity(),
        real_bubble,
        "User prompt MUST NOT overwrite DaFeiYu's real activity ledger!"
    );
    assert_eq!(brain.last_shown_bubble().as_deref(), Some(real_bubble));
    assert_eq!(brain.recent_real_activities(3)[0].kind, "study_paper");

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[tokio::test]
async fn golden_desktop_awareness_and_cua_to_sandbox_script_pivot() {
    use pet_brain::{BrainEngine, ExecutionRoute};

    let paths = temp_pet_paths("cua_pivot");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();

    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let bus = NeuralBus::new(64);
    let blackboard = BloodBlackboard::new(Default::default());
    let body = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let brain = BrainEngine::new(
        cfg,
        blackboard.clone(),
        bus,
        memory.clone(),
        working.clone(),
        limbs,
        body,
    );

    // 1. Seed a real temp directory of mock papers & ask DaFeiYu to compute batch file stats
    //    -> Cost-Ladder MUST proactively skip clumsy CUA and run a Seatbelt Sandbox Script directly!
    let mock_dir = paths.root.join("mock_papers");
    std::fs::create_dir_all(&mock_dir).unwrap();
    std::fs::write(mock_dir.join("alpha_cryo.pdf"), vec![b'A'; 4096]).unwrap();
    std::fs::write(mock_dir.join("beta_bio.pdf"), vec![b'B'; 8192]).unwrap();

    let snap = blackboard.latest();
    let dir_prompt = format!("帮我统计一下 {} 里所有 pdf 的数量和大小 Top 5", mock_dir.display());
    let out_direct = brain
        .computer_task
        .execute_task(&dir_prompt, "m-direct", &snap, None)
        .await
        .expect("direct sandbox script execution");
    assert_eq!(out_direct.route, ExecutionRoute::DirectSandboxScript);
    assert!(out_direct.verified_success);
    let stdout_dir = out_direct.script_stdout.as_deref().unwrap_or("");
    assert!(
        stdout_dir.contains("\"pdf_count\": 2") && stdout_dir.contains("beta_bio.pdf"),
        "Expected real Seatbelt sandbox script output with exact file stats, got: {stdout_dir}"
    );

    // 2. Pressure-test explicit GUI CUA (Calculator big-number multiplication):
    //    -> Attempts real Desktop CUA -> self-discovers friction (AX denied OR awkward multi-click repetition)
    //    -> records a `cua_lesson` in SQLite memory -> automatically pivots to Seatbelt Sandbox Script
    //    -> computes exact real math answer (121932631112635269)!
    let cua_prompt = "用 CUA 帮我在计算器里点按钮算出 987654321 × 123456789";
    let out_pivot = brain
        .computer_task
        .execute_task(cua_prompt, "m-pivot", &snap, None)
        .await
        .expect("cua -> sandbox script pivot");
    assert_eq!(out_pivot.route, ExecutionRoute::CuaPivotedToSandboxScript);
    assert!(out_pivot.friction_discovered.is_some(), "Should record self-discovered CUA friction");
    assert!(out_pivot.verified_success);
    assert!(
        out_pivot
            .script_stdout
            .as_deref()
            .unwrap_or("")
            .contains("121932631112635269"),
        "Expected exact verified calculation from sandbox script, got: {:?}",
        out_pivot.script_stdout
    );

    let lessons = memory.search_semantic_facts("CUA 沙盒脚本", 5).unwrap();
    assert!(
        lessons.iter().any(|f| f.category == "cua_lesson"),
        "Expected DaFeiYu to persist a `cua_lesson` in semantic memory after self-discovering friction!"
    );

    let _ = std::fs::remove_dir_all(&paths.root);
}

#[test]
fn golden_human_neuroendocrine_axes_and_behavior_coupling() {
    use pet_endocrine::{evaluate_circadian_baseline, evaluate_hpg_profile};

    // 1. Verify Stricker (2006) clinical HPG reference curve landmarks across a 28-day cycle
    let d2_men = evaluate_hpg_profile(1.0, 28);
    let d13_preov = evaluate_hpg_profile(11.8, 28);
    let d14_lh = evaluate_hpg_profile(12.8, 28);
    let d21_luteal = evaluate_hpg_profile(20.0, 28);
    let d26_withdraw = evaluate_hpg_profile(25.0, 28);

    assert!(d2_men.estradiol_pg_ml < 55.0 && d2_men.progesterone_ng_ml < 1.0);
    assert!(
        d13_preov.estradiol_pg_ml > 250.0,
        "Pre-ovulatory E2 surge expected >250 pg/mL, got {}",
        d13_preov.estradiol_pg_ml
    );
    assert!(
        d14_lh.lh_miu_ml > 35.0,
        "Day 14 LH surge expected >35 mIU/mL, got {}",
        d14_lh.lh_miu_ml
    );
    assert!(
        d21_luteal.progesterone_ng_ml > 12.0 && d21_luteal.allopregnanolone_nm > 3.0,
        "Mid-luteal P4/ALLO peak expected high, got P4={} ALLO={}",
        d21_luteal.progesterone_ng_ml,
        d21_luteal.allopregnanolone_nm
    );
    assert!(
        d21_luteal.basal_body_temp_c > d2_men.basal_body_temp_c + 0.30,
        "Biphasic BBT shift expected >= +0.30°C in luteal phase ({} vs {})",
        d21_luteal.basal_body_temp_c,
        d2_men.basal_body_temp_c
    );
    assert!(
        d26_withdraw.p4_withdrawal_index > 0.35,
        "Late-luteal P4/ALLO withdrawal index expected >0.35, got {}",
        d26_withdraw.p4_withdrawal_index
    );

    // 2. Verify Clow (2010) Morning CAR Cortisol vs Borbély Nocturnal Melatonin & Periovulatory Testosterone
    let (cort_am, mel_am, t_am_ov) = evaluate_circadian_baseline(8.3, 13.5);
    let (cort_night, mel_night, t_pm_men) = evaluate_circadian_baseline(2.5, 2.0);
    assert!(cort_am > 16.0 && cort_night < 5.0, "CAR morning cortisol must vastly exceed nocturnal nadir");
    assert!(mel_night > 55.0 && mel_am < 6.0, "Nocturnal melatonin must vastly exceed daytime baseline");
    assert!(t_am_ov > t_pm_men + 10.0, "Morning ovulatory testosterone must exceed nocturnal menstrual baseline");

    // 3. End-to-end Engine behavioral coupling: Ovulatory E2/T lift vs Late-Luteal Withdrawal + Oxytocin Stress Buffering
    let mut cfg = PetConfig::default();
    cfg.hormone_cycle.enabled = true;
    cfg.hormone_cycle.initial_day = 14;
    let mut engine = EndocrineEngine::from_config(&cfg);
    let now = 1_764_500_000_u64;

    let snap_ov = engine.tick(1.0, now, &[]);
    assert!(snap_ov.estradiol_pg_ml > 180.0);
    assert!(snap_ov.lh_miu_ml > 25.0);
    assert!(!snap_ov.endocrine_behavior_summary.is_empty());

    let snap_withdraw = engine.tick(
        1.0,
        now + 1,
        &[OrganismEvent::Command(CommandAction::SetHormoneDay { day: 26 })],
    );
    assert!(snap_withdraw.p4_withdrawal_index > 0.35);
    assert!(
        snap_withdraw.serotonin_serenity < snap_ov.serotonin_serenity,
        "Late-luteal withdrawal must dip effective 5-HT relative to high-E2 ovulatory phase"
    );

    // Trigger acute stress then pet DaFeiYu -> Oxytocin stress-buffering lowers acute cortisol!
    let snap_stressed = engine.tick(
        1.0,
        now + 2,
        &[OrganismEvent::PainSignal {
            kind: pet_spine::PainKind::ToolErrorSpike,
            target_crate: "pet-limbs".to_string(),
            context_dump: "test stress".to_string(),
        }],
    );
    let snap_soothed = engine.tick(
        1.0,
        now + 3,
        &[
            OrganismEvent::UserPetted { intensity: 1.0 },
            OrganismEvent::UserPetted { intensity: 1.0 },
        ],
    );
    assert!(
        snap_soothed.cortisol_ug_dl < snap_stressed.cortisol_ug_dl,
        "Oxytocin-mediated petting must actively buffer cortisol ({} -> {})",
        snap_stressed.cortisol_ug_dl,
        snap_soothed.cortisol_ug_dl
    );
}

#[test]
fn golden_cardiac_sleep_architecture_and_whole_body_coupling() {
    use pet_endocrine::{
        evaluate_cardiac_cycle_baseline, evaluate_hpg_profile, evaluate_sleep_cycle_baseline,
    };

    // 1. Verify Jasinski (2024) / Goodale (2019) menstrual RHR shift (+3..4.6 bpm luteal)
    //    & Schmalenberger (2019) vmHRV drop from follicular -> late-luteal!
    let d5_hpg = evaluate_hpg_profile(4.0, 28);
    let d21_hpg = evaluate_hpg_profile(20.0, 28);
    let d26_hpg = evaluate_hpg_profile(25.0, 28);

    let c_d5 = evaluate_cardiac_cycle_baseline(
        d5_hpg.canonical_day,
        11.0,
        d5_hpg.progesterone_ng_ml,
        d5_hpg.p4_withdrawal_index,
        d5_hpg.basal_body_temp_c,
    );
    let c_d26 = evaluate_cardiac_cycle_baseline(
        d26_hpg.canonical_day,
        11.0,
        d26_hpg.progesterone_ng_ml,
        d26_hpg.p4_withdrawal_index,
        d26_hpg.basal_body_temp_c,
    );
    assert!(
        c_d26.resting_hr_bpm >= c_d5.resting_hr_bpm + 2.8,
        "Late-luteal RHR must exceed early-follicular nadir by >= 2.8 bpm ({} vs {})",
        c_d26.resting_hr_bpm,
        c_d5.resting_hr_bpm
    );
    assert!(
        c_d26.baseline_hrv_rmssd_ms < c_d5.baseline_hrv_rmssd_ms - 8.0,
        "Late-luteal vmHRV (RMSSD) must drop significantly below follicular ({} vs {})",
        c_d26.baseline_hrv_rmssd_ms,
        c_d5.baseline_hrv_rmssd_ms
    );

    // 2. Verify Baker & Lee (2018/2022) menstrual sleep architecture:
    //    Mid-luteal P4/ALLO enhances N2 sleep spindles; late-luteal withdrawal raises fragmentation!
    let s_d10 = evaluate_sleep_cycle_baseline(10.0, 2.0, 0.4, 0.40, 0.0, 36.42, 60.0);
    let s_d21 = evaluate_sleep_cycle_baseline(
        d21_hpg.canonical_day,
        2.0,
        d21_hpg.progesterone_ng_ml,
        d21_hpg.allopregnanolone_nm,
        d21_hpg.p4_withdrawal_index,
        d21_hpg.basal_body_temp_c,
        60.0,
    );
    let s_d26 = evaluate_sleep_cycle_baseline(
        d26_hpg.canonical_day,
        2.0,
        d26_hpg.progesterone_ng_ml,
        d26_hpg.allopregnanolone_nm,
        d26_hpg.p4_withdrawal_index,
        d26_hpg.basal_body_temp_c,
        60.0,
    );
    assert!(
        s_d21.spindle_density > s_d10.spindle_density + 0.25,
        "Mid-luteal P4/ALLO must significantly enhance N2 sleep spindles ({} vs {})",
        s_d21.spindle_density,
        s_d10.spindle_density
    );
    assert!(
        s_d26.hormonal_fragmentation > s_d10.hormonal_fragmentation + 0.15,
        "Late-luteal P4 withdrawal must raise sleep fragmentation ({} vs {})",
        s_d26.hormonal_fragmentation,
        s_d10.hormonal_fragmentation
    );

    // 3. End-to-end Engine Whole-Body Coupling: Ovulatory high-E2/HRV/Entropy vs Late-Luteal Stress
    let mut cfg = PetConfig::default();
    cfg.hormone_cycle.enabled = true;
    cfg.hormone_cycle.initial_day = 14;
    let mut engine = EndocrineEngine::from_config(&cfg);
    let mut now = 1_764_500_000_u64;

    // Set clear morning/midday hour (11:00) and settle ODE over 15 ticks
    let mut snap_ov = engine.tick(
        1.0,
        now,
        &[OrganismEvent::Command(CommandAction::SetCircadianHour {
            hour: Some(11.0),
        })],
    );
    for _ in 0..15 {
        now += 1;
        snap_ov = engine.tick(1.0, now, &[]);
    }
    assert_eq!(snap_ov.sleep_stage, "Wake");
    assert!(snap_ov.cognitive_entropy > 0.58, "Ovulatory cognitive_entropy expected >0.58, got {}", snap_ov.cognitive_entropy);
    assert!(snap_ov.voice_pitch_mult > 1.01, "Ovulatory E2 pitch lift expected >1.01, got {}", snap_ov.voice_pitch_mult);
    assert!(!snap_ov.speech_style_cue.is_empty());

    // Switch to Late-Luteal D26 + acute stress -> HR rises, HRV drops, cognitive_entropy & mindset_resilience narrow!
    now += 1;
    let mut snap_stress = engine.tick(
        1.0,
        now,
        &[
            OrganismEvent::Command(CommandAction::SetHormoneDay { day: 26 }),
            OrganismEvent::PainSignal {
                kind: pet_spine::PainKind::ToolErrorSpike,
                target_crate: "pet-limbs".to_string(),
                context_dump: "stress spike".to_string(),
            },
            OrganismEvent::PainSignal {
                kind: pet_spine::PainKind::CuaMissSpike,
                target_crate: "pet-limbs".to_string(),
                context_dump: "stress spike 2".to_string(),
            },
        ],
    );
    for _ in 0..8 {
        now += 1;
        snap_stress = engine.tick(1.0, now, &[]);
    }
    assert!(
        snap_stress.heart_rate_bpm > snap_ov.heart_rate_bpm + 6.0,
        "Sympathetic stress + late-luteal must elevate HR ({} vs {})",
        snap_stress.heart_rate_bpm,
        snap_ov.heart_rate_bpm
    );
    assert!(
        snap_stress.hrv_rmssd_ms < snap_ov.hrv_rmssd_ms - 8.0,
        "Stress + late-luteal must depress HRV ({} vs {})",
        snap_stress.hrv_rmssd_ms,
        snap_ov.hrv_rmssd_ms
    );
    assert!(
        snap_stress.cognitive_entropy < snap_ov.cognitive_entropy,
        "High cortisol + low HRV must narrow cognitive_entropy ({} vs {})",
        snap_stress.cognitive_entropy,
        snap_ov.cognitive_entropy
    );
    assert!(
        snap_stress.mindset_resilience < snap_ov.mindset_resilience,
        "Stress + withdrawal must lower mindset_resilience ({} vs {})",
        snap_stress.mindset_resilience,
        snap_ov.mindset_resilience
    );
    assert!(
        snap_stress.metabolic_burn_mult > snap_ov.metabolic_burn_mult,
        "Elevated BBT + fast HR must raise metabolic_burn_mult ({} vs {})",
        snap_stress.metabolic_burn_mult,
        snap_ov.metabolic_burn_mult
    );

    // 4. Nocturnal Melatonin (02:30) slows speech cadence & elevates sleep drive
    let mut night_engine = EndocrineEngine::from_config(&cfg);
    let snap_night = night_engine.tick(
        1.0,
        now,
        &[OrganismEvent::Command(CommandAction::SetCircadianHour {
            hour: Some(2.5),
        })],
    );
    assert!(snap_night.melatonin_pg_ml > 50.0);
    assert!(
        snap_night.voice_speed_mult < snap_ov.voice_speed_mult,
        "Nocturnal melatonin must slow speaking cadence ({} vs {})",
        snap_night.voice_speed_mult,
        snap_ov.voice_speed_mult
    );

    // 5. Somers (1993) Sleep Architecture Cardiac Physiology: N1 -> N2 -> N3 (HR nadir / HRV peak) -> REM (HR rebound + entropy surge!)
    let mut sleep_engine = EndocrineEngine::from_config(&cfg);
    sleep_engine.core.stamina = 30.0;
    sleep_engine.core.adenosine = 0.80;
    let mut t = 1_764_600_000_u64;
    let mut snap_awake = sleep_engine.tick(
        1.0,
        t,
        &[OrganismEvent::Command(CommandAction::SetCircadianHour {
            hour: Some(23.5),
        })],
    );
    for _ in 0..10 {
        t += 1;
        snap_awake = sleep_engine.tick(1.0, t, &[]);
    }

    t += 1;
    let mut snap_sleep = sleep_engine.tick(
        1.0,
        t,
        &[OrganismEvent::Command(CommandAction::TriggerSleep)],
    );
    assert_eq!(snap_sleep.sleep_stage, "N1");

    // Advance into deep N3 slow-wave sleep (~340s in NREM)
    for _ in 0..34 {
        t += 10;
        snap_sleep = sleep_engine.tick(10.0, t, &[]);
    }
    assert_eq!(snap_sleep.sleep_stage, "N3", "Expected deep N3 SWS after ~340s NREM");
    assert!(
        snap_sleep.heart_rate_bpm < snap_awake.heart_rate_bpm - 8.0,
        "N3 SWS must deeply lower HR ({} vs awake {})",
        snap_sleep.heart_rate_bpm,
        snap_awake.heart_rate_bpm
    );
    assert!(
        snap_sleep.hrv_rmssd_ms > snap_awake.hrv_rmssd_ms + 12.0,
        "N3 SWS must peak parasympathetic HRV ({} vs awake {})",
        snap_sleep.hrv_rmssd_ms,
        snap_awake.hrv_rmssd_ms
    );

    // Advance into REM dreaming
    let mut saw_rem = false;
    let mut snap_rem = snap_sleep.clone();
    for _ in 0..40 {
        t += 15;
        let s = sleep_engine.tick(15.0, t, &[]);
        if s.sleep_stage == "REM" {
            saw_rem = true;
            snap_rem = s;
            break;
        }
    }
    assert!(saw_rem, "Expected progression from N3 slow-wave sleep into REM dreaming");
    // Step a few ticks in REM so cardiac ODE settles to REM sympathetic rebound
    for _ in 0..6 {
        t += 2;
        snap_rem = sleep_engine.tick(2.0, t, &[]);
    }
    assert_eq!(snap_rem.sleep_stage, "REM");
    assert!(
        snap_rem.heart_rate_bpm > snap_sleep.heart_rate_bpm + 6.0,
        "REM must rebound HR above N3 nadir (REM {} vs N3 {})",
        snap_rem.heart_rate_bpm,
        snap_sleep.heart_rate_bpm
    );
    assert!(
        snap_rem.cognitive_entropy >= 0.76,
        "REM dreaming must boost associative cognitive_entropy >= 0.76, got {}",
        snap_rem.cognitive_entropy
    );

    // 6. StateHandoffBundle round-trip preserves cardiac & sleep_architecture gland states!
    let (core_v, glands) = sleep_engine.export_states();
    assert!(glands.contains_key("cardiac_autonomic"));
    assert!(glands.contains_key("sleep_architecture"));
    let mut restored = EndocrineEngine::from_config(&cfg);
    restored.import_states(core_v, &glands);
    let snap_restored = restored.tick(0.0, t, &[]);
    assert_eq!(snap_restored.sleep_stage, snap_rem.sleep_stage);
    assert!((snap_restored.heart_rate_bpm - snap_rem.heart_rate_bpm).abs() < 3.0);
}

#[test]
fn golden_gut_brain_kaduk_gibbons_hantsoo_and_tip_dopamine() {
    let cfg = PetConfig::default();
    let mut engine = EndocrineEngine::from_config(&cfg);
    let now = 1_764_550_000_u64;

    // 1. Baseline daytime euglycemia
    let base = engine.tick(
        1.0,
        now,
        &[
            OrganismEvent::Command(CommandAction::SetHormoneDay { day: 10 }),
            OrganismEvent::Command(CommandAction::SetCircadianHour { hour: Some(11.0) }),
        ],
    );
    assert!(base.blood_glucose_mg_dl >= 85.0 && base.blood_glucose_mg_dl <= 115.0);

    // 2. Kaduk et al. (2026): low glucose + high ghrelin -> conscious interoceptive hunger mediates mood dip
    let hungry = engine.tick(
        1.0,
        now + 1,
        &[OrganismEvent::Command(CommandAction::SimulateHunger { hunger: 0.92 })],
    );
    assert!(
        hungry.blood_glucose_mg_dl < 82.0 && hungry.ghrelin_pg_ml > 580.0,
        "Expected fasting low glucose & high ghrelin, got glucose={} ghrelin={}",
        hungry.blood_glucose_mg_dl,
        hungry.ghrelin_pg_ml
    );
    assert!(
        hungry.interoceptive_hunger > 0.55,
        "Expected conscious hunger > 0.55, got {}",
        hungry.interoceptive_hunger
    );
    assert!(
        hungry.serotonin_serenity < base.serotonin_serenity && hungry.irritability > base.irritability,
        "Kaduk (2026): interoceptive hunger must dip 5-HT ({} -> {}) and raise hangry irritability ({} -> {})",
        base.serotonin_serenity,
        hungry.serotonin_serenity,
        base.irritability,
        hungry.irritability
    );

    // 3. Gibbons et al. (2013): high-protein/fat salmon_bowl drives higher Active GLP-1 than high-carb white_rice,
    //    while white_rice produces steeper immediate blood glucose spike!
    let mut eng_rice = EndocrineEngine::from_config(&cfg);
    let mut eng_salmon = EndocrineEngine::from_config(&cfg);
    let _ = eng_rice.tick(1.0, now, &[OrganismEvent::Command(CommandAction::SimulateHunger { hunger: 0.85 })]);
    let _ = eng_salmon.tick(1.0, now, &[OrganismEvent::Command(CommandAction::SimulateHunger { hunger: 0.85 })]);
    let after_rice = eng_rice.tick(1.0, now + 1, &[OrganismEvent::ConsumableFed { item_id: "white_rice".to_string() }]);
    let after_salmon = eng_salmon.tick(1.0, now + 1, &[OrganismEvent::ConsumableFed { item_id: "salmon_bowl".to_string() }]);
    assert!(
        after_salmon.glp1_ng_l > after_rice.glp1_ng_l + 10.0,
        "Gibbons (2013): high-protein/fat salmon_bowl must raise Active GLP-1 higher than white_rice ({} vs {})",
        after_salmon.glp1_ng_l,
        after_rice.glp1_ng_l
    );
    assert!(
        after_rice.blood_glucose_mg_dl > after_salmon.blood_glucose_mg_dl + 5.0,
        "Gibbons (2013): high-carb white_rice must spike blood glucose steeper than salmon_bowl ({} vs {})",
        after_rice.blood_glucose_mg_dl,
        after_salmon.blood_glucose_mg_dl
    );

    // 4. Hantsoo & Epperson (2020): 48h GABA-A α4/δ receptor adaptation mismatch peaks during late-luteal withdrawal
    let d14 = engine.tick(1.0, now + 2, &[OrganismEvent::Command(CommandAction::SetHormoneDay { day: 14 })]);
    let d26 = engine.tick(1.0, now + 3, &[OrganismEvent::Command(CommandAction::SetHormoneDay { day: 26 })]);
    assert!(d14.gaba_a_receptor_mismatch < 0.05);
    assert!(
        d26.gaba_a_receptor_mismatch > 0.35,
        "Hantsoo (2020): expected late-luteal GABA-A receptor mismatch > 0.35 on Day 26, got {}",
        d26.gaba_a_receptor_mismatch
    );

    // 5. Shell Coin `UserTipped` boosts Dopamine, Oxytocin & creates thrilled cardiac flutter!
    let before_tip = engine.tick(2.0, now + 5, &[]);
    let after_tip = engine.tick(
        2.0,
        now + 7,
        &[OrganismEvent::UserTipped {
            amount: 10,
            message_id: "msg-tip-test".to_string(),
            excerpt: "测试投币".to_string(),
        }],
    );
    assert!(
        after_tip.dopamine_seeking > before_tip.dopamine_seeking + 0.08,
        "UserTipped must surge mesolimbic Dopamine ({} -> {})",
        before_tip.dopamine_seeking,
        after_tip.dopamine_seeking
    );
    assert!(
        after_tip.oxytocin_bond > before_tip.oxytocin_bond + 0.05,
        "UserTipped must lift Oxytocin bond ({} -> {})",
        before_tip.oxytocin_bond,
        after_tip.oxytocin_bond
    );
    assert!(
        after_tip.heart_rate_bpm > before_tip.heart_rate_bpm + 1.5,
        "UserTipped must trigger happy phasic heart-rate flutter ({} -> {})",
        before_tip.heart_rate_bpm,
        after_tip.heart_rate_bpm
    );

    // 6. Wishlist Keepsake `warm_blanket` cushions menstrual stamina cap & boosts sleep efficiency!
    let d2_before = engine.tick(1.0, now + 10, &[OrganismEvent::Command(CommandAction::SetHormoneDay { day: 2 })]);
    let d2_after = engine.tick(
        1.0,
        now + 11,
        &[OrganismEvent::KeepsakeUnlocked {
            item_id: "warm_blanket".to_string(),
        }],
    );
    assert!(
        d2_after.stamina_cap > d2_before.stamina_cap + 4.0,
        "warm_blanket keepsake must cushion menstrual stamina_cap ({} -> {})",
        d2_before.stamina_cap,
        d2_after.stamina_cap
    );
    assert!(
        d2_after.sleep_efficiency >= d2_before.sleep_efficiency + 0.02,
        "warm_blanket keepsake must improve sleep efficiency ({} -> {})",
        d2_before.sleep_efficiency,
        d2_after.sleep_efficiency
    );
}

#[test]
fn golden_agent_workload_hormone_cardiac_and_sleep_dwell_stability() {
    let cfg = PetConfig::default();
    let now = 1_764_700_000_u64;

    // 1. Calm Follicular baseline (Day 10, 11:00) vs high Agent workload (0.85, 2 tasks)
    let mut eng_foll = EndocrineEngine::from_config(&cfg);
    let mut t = now;
    let mut idle_foll = eng_foll.tick(
        1.0,
        t,
        &[
            OrganismEvent::Command(CommandAction::SetHormoneDay { day: 10 }),
            OrganismEvent::Command(CommandAction::SetCircadianHour { hour: Some(11.0) }),
        ],
    );
    for _ in 0..8 {
        t += 1;
        idle_foll = eng_foll.tick(
            1.0,
            t,
            &[OrganismEvent::AgentWorkloadSample {
                load: 0.0,
                active_tasks: 0,
                label: "空闲静息".to_string(),
            }],
        );
    }

    let mut busy_foll = idle_foll.clone();
    for _ in 0..12 {
        t += 1;
        busy_foll = eng_foll.tick(
            1.0,
            t,
            &[OrganismEvent::AgentWorkloadSample {
                load: 0.85,
                active_tasks: 2,
                label: "桌面CUA/沙盒脚本执行 (+1并行)".to_string(),
            }],
        );
    }
    let delta_hr_foll = busy_foll.heart_rate_bpm - idle_foll.heart_rate_bpm;
    assert!(
        delta_hr_foll > 12.0,
        "High Agent workload must substantially elevate HR ({} -> {}, delta={})",
        idle_foll.heart_rate_bpm,
        busy_foll.heart_rate_bpm,
        delta_hr_foll
    );
    assert!(
        busy_foll.hrv_rmssd_ms < idle_foll.hrv_rmssd_ms - 8.0,
        "High Agent workload must withdraw vagal HRV ({} -> {})",
        idle_foll.hrv_rmssd_ms,
        busy_foll.hrv_rmssd_ms
    );
    assert!(busy_foll.agent_workload > 0.65);
    assert_eq!(busy_foll.active_agent_tasks, 2);

    // 2. Post-task Heart-Rate Recovery (HRR): returning to idle smoothly brings HR back down
    let mut rec_foll = busy_foll.clone();
    for _ in 0..35 {
        t += 1;
        rec_foll = eng_foll.tick(
            1.0,
            t,
            &[OrganismEvent::AgentWorkloadSample {
                load: 0.0,
                active_tasks: 0,
                label: "空闲静息".to_string(),
            }],
        );
    }
    assert!(
        rec_foll.heart_rate_bpm < busy_foll.heart_rate_bpm - 10.0,
        "Post-task HRR must smoothly recover HR downward ({} -> {})",
        busy_foll.heart_rate_bpm,
        rec_foll.heart_rate_bpm
    );

    // 3. Hormone × Workload interaction: Late-Luteal P4 withdrawal (Day 26) + sleep debt / low ATP
    //    amplifies HR workload reactivity vs calm Follicular + oxytocin baseline (Berntson 1994; Luft 2009)!
    let mut eng_lut = EndocrineEngine::from_config(&cfg);
    eng_lut.core.stamina = 32.0;
    let mut tl = now;
    let mut idle_lut = eng_lut.tick(
        1.0,
        tl,
        &[
            OrganismEvent::Command(CommandAction::SetHormoneDay { day: 26 }),
            OrganismEvent::Command(CommandAction::SetCircadianHour { hour: Some(11.0) }),
        ],
    );
    // Let luteal idle baseline settle cleanly (no transient decaying pain spike confounding delta)
    for _ in 0..15 {
        tl += 1;
        idle_lut = eng_lut.tick(
            1.0,
            tl,
            &[OrganismEvent::AgentWorkloadSample {
                load: 0.0,
                active_tasks: 0,
                label: "空闲静息".to_string(),
            }],
        );
    }
    let mut busy_lut = idle_lut.clone();
    for _ in 0..12 {
        tl += 1;
        busy_lut = eng_lut.tick(
            1.0,
            tl,
            &[OrganismEvent::AgentWorkloadSample {
                load: 0.85,
                active_tasks: 2,
                label: "桌面CUA/沙盒脚本执行 (+1并行)".to_string(),
            }],
        );
    }
    let delta_hr_lut = busy_lut.heart_rate_bpm - idle_lut.heart_rate_bpm;
    assert!(
        delta_hr_lut > delta_hr_foll + 3.0,
        "Late-luteal P4 withdrawal + low ATP must amplify HR workload reactivity (luteal ΔHR={:.1} vs follicular ΔHR={:.1})",
        delta_hr_lut,
        delta_hr_foll
    );
    assert!(
        busy_lut.heart_rate_bpm > busy_foll.heart_rate_bpm + 6.0,
        "Peak HR under load must be markedly higher in late-luteal vs follicular ({:.1} vs {:.1})",
        busy_lut.heart_rate_bpm,
        busy_foll.heart_rate_bpm
    );

    // 4. Sleep Dwell Stability: pressing TriggerSleep while rested MUST NOT jump out of NREM or wake up after 1s!
    let mut eng_sleep = EndocrineEngine::from_config(&cfg);
    eng_sleep.core.stamina = 92.0;
    eng_sleep.core.adenosine = 0.05;
    let mut ts = now;
    let s0 = eng_sleep.tick(1.0, ts, &[OrganismEvent::Command(CommandAction::TriggerSleep)]);
    assert_eq!(s0.lifecycle_phase, LifecyclePhase::NremConsolidating);
    assert_eq!(s0.sleep_stage, "N1");

    // Advance 200 seconds: must stay steadily in NREM (N1 -> N2 -> N3), never waking prematurely!
    let mut s_mid = s0.clone();
    for _ in 0..20 {
        ts += 10;
        s_mid = eng_sleep.tick(10.0, ts, &[]);
        assert_eq!(
            s_mid.lifecycle_phase,
            LifecyclePhase::NremConsolidating,
            "Rested TriggerSleep must remain steadily in NREM during dwell (at t+{})",
            ts - now
        );
    }
    assert!(
        matches!(s_mid.sleep_stage.as_str(), "N2" | "N3"),
        "Expected progression into N2/N3 during NREM dwell, got {}",
        s_mid.sleep_stage
    );

    // 5. Dedicated REM Dream Trigger (`TriggerDreamAnalysis`): enters RemDreaming and stays dreaming for >= 150s!
    ts += 1;
    let s_rem = eng_sleep.tick(
        1.0,
        ts,
        &[OrganismEvent::Command(CommandAction::TriggerDreamAnalysis)],
    );
    assert_eq!(s_rem.lifecycle_phase, LifecyclePhase::RemDreaming);
    assert_eq!(s_rem.sleep_stage, "REM");
    assert_eq!(s_rem.avatar_pose_hint, "dreaming_rem");

    for _ in 0..15 {
        ts += 10;
        let s_stay = eng_sleep.tick(10.0, ts, &[]);
        assert_eq!(
            s_stay.lifecycle_phase,
            LifecyclePhase::RemDreaming,
            "TriggerDreamAnalysis must hold RemDreaming steadily for >= 150s"
        );
        assert_eq!(s_stay.sleep_stage, "REM");
    }
}

#[tokio::test]
async fn golden_personal_digital_life_architecture() {
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "offline".to_string();
    let now = 1_760_000_000_u64;

    // 1. Individual BioGenome + Interoception + Non-Stereotyped Speech Cue + 4th-Timescale Personality
    let g1 = pet_endocrine::BioGenome::generate_unique("dafeiyu-individual-alpha");
    let g2 = pet_endocrine::BioGenome::generate_unique("dafeiyu-individual-beta");
    assert_ne!(g1.genome_id, g2.genome_id);

    let mut eng = EndocrineEngine::from_config(&cfg);
    eng.apply_genome(g1.clone());
    eng.set_relationship_trust(0.82);

    // Move to Day 2 menstrual phase + simulate pain/work + warm care -> continuous discomfort & non-stereotyped cue!
    let snap_m = eng.tick(
        60.0,
        now,
        &[
            OrganismEvent::Command(CommandAction::SetHormoneDay { day: 2 }),
            OrganismEvent::UserPrompt {
                text: "今天感觉怎么样？".to_string(),
                attached_ticket: None,
                image_paths: Vec::new(),
                image_ocr_text: None,
            },
        ],
    );
    assert!(!snap_m.genome_summary.is_empty());
    assert!(!snap_m.personality_summary.is_empty());
    assert!(!snap_m.dominant_motivation.is_empty());
    assert!(
        !snap_m.speech_style_cue.contains("行经期偏慵懒娇气"),
        "Speech style cue must arise from continuous interoception, not menstrual stereotypes: {}",
        snap_m.speech_style_cue
    );
    assert!(snap_m.social_saturation > 0.18, "User prompt should gently raise social_saturation");

    // Export/import round-trip preserves BioGenome, InteroceptionState, and SlowPersonalityTraits
    let (core_json, glands_json) = eng.export_states();
    assert!(glands_json.contains_key("bio_genome"));
    assert!(glands_json.contains_key("interoception"));
    assert!(glands_json.contains_key("slow_personality"));
    let mut eng2 = EndocrineEngine::from_config(&cfg);
    eng2.import_states(core_json, &glands_json);
    assert_eq!(eng2.genome.genome_id, g1.genome_id);

    // 2. DigitalLifeEngine: Differentiated Interests/Values, Opinion Evolution, Goals, Diary,
    //    Salience Episodic Recall, Realm Isolation, Enhanced REM Dream & Tiered Directory Privacy!
    let memory = MemoryStore::open_in_memory().unwrap();
    let llm = Arc::new(pet_brain::LlmClient::new(cfg.llm.clone()));
    let dl = pet_brain::DigitalLifeEngine::new(cfg.clone(), memory.clone(), llm.clone());
    dl.bootstrap_if_empty();

    let goals = memory.list_autonomous_goals(Some("active"), 5).unwrap();
    assert!(!goals.is_empty(), "Bootstrap should seed initial autonomous goals");

    // Differentiate host vs self vs shared & verify opinion evolution logging + `own_opinion` sync
    memory
        .upsert_interest_or_value(
            "硬核极客桌宠",
            "host",
            "interest",
            "主人很喜欢折腾底层 Rust 和临床内分泌模型",
            0.90,
            0.95,
            None,
            None,
        )
        .unwrap();
    memory
        .upsert_interest_or_value(
            "深海鲸歌与海洋声学",
            "self",
            "stance",
            "更认同把声波当作深海里的社交语言，而不只是物理信号",
            0.92,
            0.90,
            Some("自己读完海洋声学笔记后的想法升级"),
            None,
        )
        .unwrap();

    // Realm isolation: hypothetical dream must NEVER leak into factual semantic or episodic search
    memory
        .upsert_semantic_fact_in_realm(
            "dream_insight",
            "虚构深海火星之旅",
            "梦里和主人坐潜艇去火星听鲸歌",
            0.99,
            None,
            pet_memory::REALM_HYPOTHETICAL_DREAM,
        )
        .unwrap();
    let factual_hits = memory.search_semantic_facts_salient("火星 鲸歌", 5, true).unwrap();
    assert!(
        factual_hits.iter().all(|f| f.subject != "虚构深海火星之旅"),
        "Hypothetical dream fact leaked into factual recall!"
    );

    // Real episodic memory recall works and populates prompt context block!
    memory
        .record_episode_in_realm(
            "半夜一起排查 Rust 并发锁并成功通过全部测试，成就感满满",
            "real episode trace",
            0.90,
            pet_memory::REALM_REAL_EXPERIENCE,
        )
        .unwrap();
    let diary_msg = dl.maybe_write_personal_diary(&snap_m, 0.90, true).await.unwrap();
    assert!(diary_msg.is_some(), "Expression drive should write personal diary entry");

    let dream_rep = dl
        .run_enhanced_rem_dream("主人", &snap_m, "跨界串联测试洞察")
        .await
        .unwrap();
    assert!(dream_rep.replayed_episodes >= 1);
    assert!(!dream_rep.reflection_summary.is_empty());

    let ctx_block = dl.build_prompt_context_block(
        "Rust 并发",
        &snap_m,
        &snap_m.genome_summary,
        &snap_m.personality_summary,
    );
    assert!(ctx_block.contains("自我模型、独立兴趣与价值观"));
    assert!(ctx_block.contains("小心愿与自主目标"));
    assert!(ctx_block.contains("真实情景回忆"));
    assert!(ctx_block.contains("最近的手记与梦境"));

    // Tiered directory exploration privacy check
    let tmp = std::env::temp_dir().join(format!("pet-life-test-{}", Uuid::new_v4()));
    let paths = PetPaths::from_root(tmp);
    paths.ensure_layout().unwrap();
    let bus = NeuralBus::new(32);
    let body: Arc<dyn pet_spine::BodyBridge> = Arc::new(MockBody::default());
    let limbs = Arc::new(
        LimbSystem::new(
            paths,
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let ds = pet_brain::DreamStudyEngine::new(memory, limbs, body, bus, llm, None)
        .with_exploration_zones(
            vec!["Papers".to_string()],
            vec!["Private".to_string(), "日记".to_string()],
        );
    assert!(ds.is_private_drawer("/Users/haoli/Documents/Private/notes.md"));
    assert!(ds.is_private_drawer("/Users/haoli/Documents/个人日记/2026.md"));
    assert!(!ds.is_private_drawer("/Users/haoli/Papers/2026/cryoet_paper.pdf"));
}

#[tokio::test]
async fn golden_conversational_continuity_survives_desktop_flood_and_restart() {
    use pet_brain::BrainEngine;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Spin up a local mock OpenAI-compatible SSE server that captures the EXACT `messages` JSON sent by BrainEngine!
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured_body = Arc::new(Mutex::new(String::new()));
    let captured_clone = captured_body.clone();

    let server_task = tokio::spawn(async move {
        // Handle up to 3 requests (main dialog call + optional background thought summarizer/appraisal)
        for _ in 0..3 {
            let accept_res =
                tokio::time::timeout(std::time::Duration::from_secs(6), listener.accept()).await;
            let Ok(Ok((mut sock, _))) = accept_res else {
                break;
            };
            let mut req_buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut expected_total: Option<usize> = None;
            loop {
                let n = sock.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                req_buf.extend_from_slice(&tmp[..n]);
                if expected_total.is_none() {
                    if let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let header_str = String::from_utf8_lossy(&req_buf[..pos]);
                        let content_len = header_str
                            .lines()
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        expected_total = Some(pos + 4 + content_len);
                    }
                }
                if let Some(tot) = expected_total {
                    if req_buf.len() >= tot {
                        break;
                    }
                }
            }
            let req_text = String::from_utf8_lossy(&req_buf).to_string();
            let body_part = req_text
                .split_once("\r\n\r\n")
                .map(|(_, b)| b.to_string())
                .unwrap_or_default();
            if body_part.contains("我把你造出来算不算") {
                *captured_clone.lock().await = body_part;
            }
            let sse_body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"算啊，这就是我刚才问你小爱好时最想听到的答案呀！\"}}],\"usage\":{\"total_tokens\":28}}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            if !captured_clone.lock().await.is_empty() {
                break;
            }
        }
    });

    let paths = temp_pet_paths("dialog-continuity");
    let mut cfg = PetConfig::default();
    cfg.llm.provider = "ollama".to_string();
    cfg.llm.base_url = format!("http://127.0.0.1:{port}/v1");
    cfg.llm.model = "mock-continuity".to_string();

    let now = chrono::Utc::now().timestamp().max(0) as u64;
    let t_ask = now.saturating_sub(120);

    // Phase 1: Prior conversation occurred 2 minutes ago (assistant asked about hobbies),
    // followed by 200 consecutive 1Hz desktop heartbeats + checkpoint export & restart!
    let exported_wm = {
        let mem1 = MemoryStore::open(&paths.memory_db()).unwrap();
        mem1.record_dialog_turn(
            "assistant",
            "那你呢主人，除了写 Rust 和扒电镜图，最近有没有什么纯粹图个开心、没啥用的小爱好呀？",
            t_ask,
        )
        .unwrap();
        let mut wm1 = WorkingMemory::default();
        wm1.push(
            "assistant",
            "那你呢主人，除了写 Rust 和扒电镜图，最近有没有什么纯粹图个开心、没啥用的小爱好呀？",
            t_ask,
        );
        for dt in 1..=200 {
            wm1.push("desktop", "[Antigravity] Digital Life Design | rust", t_ask + dt);
        }
        wm1.export_lines()
    };

    // Phase 2: Fresh restarted kernel opens same memory.db and restores WorkingMemory from exported lines
    let memory = MemoryStore::open(&paths.memory_db()).unwrap();
    let mut wm2 = WorkingMemory::default();
    wm2.import_lines(&exported_wm, now);
    assert_eq!(
        wm2.recent_dialog(10).len(),
        1,
        "Dialog turn must survive 200 desktop heartbeats AND export/import restart"
    );
    let working = Arc::new(Mutex::new(wm2));

    let bus = NeuralBus::new(64);
    let blackboard = BloodBlackboard::new(Default::default());
    let body: Arc<dyn pet_spine::BodyBridge> = Arc::new(MockBody::new(true));
    let limbs = Arc::new(
        LimbSystem::new(
            paths.clone(),
            memory.clone(),
            bus.clone(),
            body.clone(),
            cfg.headless_browser.clone(),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap(),
    );
    let brain = BrainEngine::new(
        cfg,
        blackboard,
        bus,
        memory.clone(),
        working,
        limbs,
        body,
    );

    let reply = brain
        .handle_user_prompt("我把你造出来算不算？", None)
        .await
        .expect("brain reply");
    let _ = server_task.await;

    assert!(reply.text.contains("小爱好"));
    let body_json_str = captured_body.lock().await.clone();
    assert!(
        !body_json_str.is_empty(),
        "Mock LLM server must receive the dialog request"
    );
    let payload: serde_json::Value = serde_json::from_str(&body_json_str).expect("valid JSON body");
    let msgs = payload["messages"].as_array().expect("messages array");

    // Verify the exact assistant hobby question was sent as an assistant role message!
    let has_prior_hobby_q = msgs.iter().any(|m| {
        m["role"].as_str() == Some("assistant")
            && m["content"]
                .as_str()
                .map(|c| c.contains("小爱好"))
                .unwrap_or(false)
    });
    assert!(
        has_prior_hobby_q,
        "LLM payload must include DaFeiYu's prior hobby question as an assistant turn! Got: {msgs:?}"
    );
    // Verify desktop observations NEVER masquerade as user messages
    assert!(
        msgs.iter().all(|m| {
            m["role"].as_str() != Some("user")
                || !m["content"]
                    .as_str()
                    .unwrap_or("")
                    .contains("[Antigravity]")
        }),
        "Desktop glances must stay in system prompt, never as user turns!"
    );
    // Verify strict alternation (no consecutive identical non-system roles, first non-system is user)
    let non_sys: Vec<&str> = msgs
        .iter()
        .skip(1)
        .filter_map(|m| m["role"].as_str())
        .collect();
    assert_eq!(non_sys.first().copied(), Some("user"));
    assert_eq!(non_sys.last().copied(), Some("user"));
    for pair in non_sys.windows(2) {
        assert_ne!(pair[0], pair[1], "Adjacent duplicate roles found: {non_sys:?}");
    }
    // Verify all 3 turns (prior assistant + user + new assistant reply) are persisted in SQLite!
    let saved = memory.recent_dialog_turns(10).unwrap();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0].role, "assistant");
    assert_eq!(saved[1].role, "user");
    assert_eq!(saved[2].role, "assistant");
}

#[test]
fn golden_conversational_sleep_word_action_consistency_and_multi_dream_loop() {
    use pet_brain::{detect_embodied_shop_purchase, parse_conversational_sleep_plan};

    let now = 1_764_524_280_u64;
    let prompt = "我一般习惯从现在睡觉到晚上7点，你也跟我作息一致吧，然后你到时候多做做梦";
    let agree_reply = "行啊，那我跟你一起睡——反正这会儿困意本来就在。晚上7点我一醒就去找你，把梦里拼出来的怪东西讲给你听。晚安主人！";
    let refuse_reply = "我这会儿精神得很，还不困呢，先不睡啦~";

    // 1. Agreeing to sleep must parse wake time (19:00), daily sleep window, dream_focus, and should_sleep_now=true!
    let plan = parse_conversational_sleep_plan(prompt, agree_reply, now)
        .expect("Expected sleep plan for host sleep-sync request");
    assert!(plan.should_sleep_now, "Expected should_sleep_now=true when DaFeiYu agrees to sleep");
    assert!(plan.dream_focus, "Expected dream_focus=true for '多做做梦'");
    assert!(plan.wake_at_unix.is_some(), "Expected parsed wake_at_unix for '晚上7点'");
    assert!(plan.daily_sleep_window.is_some(), "Expected habitual daily_sleep_window for '一般习惯/作息一致'");
    let (_, end_m) = plan.daily_sleep_window.unwrap();
    assert_eq!(end_m, 19 * 60, "Expected daily sleep window end minute = 19:00 (1140), got {end_m}");

    // 2. Genuine refusal must NOT force sleep!
    let refused = parse_conversational_sleep_plan(prompt, refuse_reply, now).unwrap();
    assert!(!refused.should_sleep_now, "Refusal reply must NEVER force sleep");

    // 3. Shop purchase verbal agreement triggers real item purchase; refusal does not!
    assert_eq!(
        detect_embodied_shop_purchase("去小卖部买杯热可可吧", "好呀，这就去买热可可~"),
        Some("hot_cocoa".to_string())
    );
    assert_eq!(
        detect_embodied_shop_purchase("去买三文鱼牛油果碗吧", "钱包不够买不起呢 🥺"),
        None
    );

    // 4. EndocrineEngine scheduled multi-dream sleep loop:
    //    Enters NREM immediately, cycles NREM -> REM -> NREM while before wake_at_unix,
    //    and wakes up cleanly once wake_at_unix arrives!
    let cfg = PetConfig::default();
    let mut engine = EndocrineEngine::from_config(&cfg);
    let wake_target = now + 900; // 15-minute test window
    let mut t = now;
    let s0 = engine.tick(
        1.0,
        t,
        &[OrganismEvent::Command(CommandAction::ScheduleSleep {
            sleep_now: true,
            wake_at_unix: Some(wake_target),
            daily_sleep_window: plan.daily_sleep_window,
            dream_focus: true,
        })],
    );
    assert_eq!(s0.lifecycle_phase, LifecyclePhase::NremConsolidating);
    assert_eq!(s0.avatar_pose_hint, "sleeping_nrem");
    assert!(s0.somatic_tags.iter().any(|tag| tag.contains("多梦模式")));

    // Step forward through first NREM -> REM -> back into 2nd NREM cycle BEFORE wake_target!
    let mut saw_first_rem = false;
    let mut looped_back_to_nrem = false;
    while t < wake_target - 30 {
        t += 20;
        let s = engine.tick(20.0, t, &[]);
        assert!(
            matches!(
                s.lifecycle_phase,
                LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
            ),
            "Must stay asleep until wake_target (t={t}, phase={:?})",
            s.lifecycle_phase
        );
        if s.lifecycle_phase == LifecyclePhase::RemDreaming {
            saw_first_rem = true;
        } else if saw_first_rem && s.lifecycle_phase == LifecyclePhase::NremConsolidating {
            looped_back_to_nrem = true;
        }
    }
    assert!(saw_first_rem, "Must enter REM dreaming during scheduled sleep");
    assert!(looped_back_to_nrem, "Must loop NREM <-> REM for multiple dreams until wake_target");

    // Pass wake_target -> wakes cleanly into ActiveWork with scheduled wake tag!
    t = wake_target + 5;
    let woken = engine.tick(5.0, t, &[]);
    assert_eq!(woken.lifecycle_phase, LifecyclePhase::ActiveWork);
    assert!(woken.somatic_tags.iter().any(|tag| tag.contains("按约定准点睡醒")));
}

#[test]
fn golden_eating_pose_and_host_idle_natural_sleep_without_fixed_bedtime() {
    let cfg = PetConfig::default();
    let mut engine = EndocrineEngine::from_config(&cfg);
    let mut t = 1_764_580_000_u64;

    // 1. Eating `white_rice` immediately drives dedicated `eating:white_rice` pose & persists across tipping!
    let s_eat = engine.tick(
        1.0,
        t,
        &[OrganismEvent::ConsumableFed {
            item_id: "white_rice".to_string(),
        }],
    );
    assert_eq!(s_eat.avatar_pose_hint, "eating:white_rice");
    assert!(s_eat.somatic_tags.iter().any(|tag| tag.contains("正在津津有味吃东西")));

    t += 3;
    let s_eat_tipped = engine.tick(
        3.0,
        t,
        &[OrganismEvent::UserTipped {
            amount: 10,
            message_id: "eat-tip-1".to_string(),
            excerpt: "吃白米饭".to_string(),
        }],
    );
    assert_eq!(
        s_eat_tipped.avatar_pose_hint, "eating:white_rice",
        "Tipping during a meal must NEVER interrupt the active eating animation!"
    );

    // After 18s meal completes, pose returns to normal awake pose
    t += 16;
    let s_done_eat = engine.tick(16.0, t, &[]);
    assert!(!s_done_eat.avatar_pose_hint.starts_with("eating:"));

    // 2. Active Mac usage at 02:30 AM must NOT force fixed-clock sleep!
    t += 5;
    let s_late_active = engine.tick(
        5.0,
        t,
        &[
            OrganismEvent::Command(CommandAction::SetCircadianHour { hour: Some(2.5) }),
            OrganismEvent::DesktopDigestChanged {
                app: "Xcode".to_string(),
                bundle_id: "com.apple.dt.Xcode".to_string(),
                title: "main.swift".to_string(),
                ocr_diff: String::new(),
                idle_secs: 2,
                privacy_redacted: false,
            },
        ],
    );
    assert!(
        matches!(
            s_late_active.lifecycle_phase,
            LifecyclePhase::ActiveWork | LifecyclePhase::IdleBored
        ),
        "Active host at 02:30 AM must NOT trigger fixed-clock sleep, got {:?}",
        s_late_active.lifecycle_phase
    );

    // 3. Long host Mac inactivity (>= 15 min) naturally puts DaFeiYu to sleep even during daytime!
    t += 10;
    let s_idle_sleep = engine.tick(
        10.0,
        t,
        &[
            OrganismEvent::Command(CommandAction::SetCircadianHour { hour: Some(14.0) }),
            OrganismEvent::DesktopDigestChanged {
                app: "Safari".to_string(),
                bundle_id: "com.apple.Safari".to_string(),
                title: "Paper".to_string(),
                ocr_diff: String::new(),
                idle_secs: 920,
                privacy_redacted: false,
            },
        ],
    );
    assert_eq!(
        s_idle_sleep.lifecycle_phase,
        LifecyclePhase::NremConsolidating,
        "Host Mac idle >= 15 min must naturally trigger autonomous sleep!"
    );
    assert_eq!(s_idle_sleep.avatar_pose_hint, "sleeping_nrem");

    // 4. Returning to actively operate Mac for >= 3s wakes her gracefully without sleep inertia!
    let mut s_return = s_idle_sleep;
    for _ in 0..4 {
        t += 1;
        s_return = engine.tick(
            1.0,
            t,
            &[OrganismEvent::DesktopDigestChanged {
                app: "Xcode".to_string(),
                bundle_id: "com.apple.dt.Xcode".to_string(),
                title: "main.swift".to_string(),
                ocr_diff: String::new(),
                idle_secs: 1,
                privacy_redacted: false,
            }],
        );
    }
    assert_eq!(
        s_return.lifecycle_phase,
        LifecyclePhase::ActiveWork,
        "Returning to operate Mac must naturally wake DaFeiYu from idle sleep"
    );
    assert_eq!(s_return.sleep_inertia_secs, 0, "Natural return wake must have zero sleep inertia");
}
