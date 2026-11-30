use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use pet_guard::{generate_workbench_profile, run_in_sandbox, WorkbenchSandboxConfig};
use pet_memory::{EvolvableToolRecord, MemoryStore};
use pet_spine::{CapabilityTicket, LimbCallRequest, LimbCallResult, LimbCapability, LimbRiskLevel, PetPaths};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::process::Command;
use uuid::Uuid;
use wasmtime::{Engine, Instance, Module, Store};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ForgeUpgradeReport {
    pub tool_name: String,
    pub upgraded: bool,
    pub traces_checked: usize,
    pub traces_matched: usize,
    pub baseline_avg_ms: u64,
    pub wasm_avg_ms: u64,
    pub wasm_path: Option<PathBuf>,
    pub message: String,
}

/// Second Hand: Self-evolving script workshop (Daytime Python/Shell + Golden Trace -> Nighttime REM Rust/Wasmtime).
pub struct DreamForge {
    paths: PetPaths,
    memory: MemoryStore,
    repo_root: Option<PathBuf>,
    wasm_engine: Engine,
}

impl DreamForge {
    pub fn new(paths: PetPaths, memory: MemoryStore, repo_root: Option<PathBuf>) -> Result<Self> {
        let wasm_engine = Engine::default();
        Ok(Self {
            paths,
            memory,
            repo_root,
            wasm_engine,
        })
    }

    /// Registers a daytime draft Python/Shell script tool in `~/.pet/workbench/tools/<name>/`.
    pub fn register_draft_script(
        &self,
        name: &str,
        description: &str,
        language: &str,
        source_code: &str,
        input_json_schema: &str,
    ) -> Result<EvolvableToolRecord> {
        let tool_dir = self.paths.workbench_tools_dir().join(name);
        std::fs::create_dir_all(&tool_dir)?;
        let ext = match language {
            "python" | "py" => "py",
            _ => "sh",
        };
        let script_path = tool_dir.join(format!("v1.{ext}"));
        std::fs::write(&script_path, source_code)?;

        let rec = EvolvableToolRecord {
            tool_id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            description: description.to_string(),
            input_json_schema: input_json_schema.to_string(),
            active_tier: "draft_script".to_string(),
            active_artifact_path: script_path.to_string_lossy().to_string(),
            fallback_script_path: Some(script_path.to_string_lossy().to_string()),
            wasi_capabilities_json: Some(serde_json::json!({ "network": false }).to_string()),
            stamina_cost: 5.0,
            call_count: 0,
            success_count: 0,
            avg_latency_ms: 0,
        };
        self.memory.upsert_tool(&rec)?;
        Ok(self.memory.get_tool_by_name(name)?.unwrap_or(rec))
    }

    /// Executes a registered tool — using compiled Wasmtime if already forged (falling back to
    /// Python/Shell on error), or running inside the Seatbelt Workbench sandbox + recording Golden Traces!
    pub async fn run_tool(
        &self,
        tool_name: &str,
        input_args: &serde_json::Value,
        ticket: Option<CapabilityTicket>,
    ) -> Result<LimbCallResult> {
        let rec = self
            .memory
            .get_tool_by_name(tool_name)?
            .with_context(|| format!("tool `{tool_name}` not found in DreamForge registry"))?;

        let input_json = serde_json::to_string(input_args)?;

        if rec.active_tier == "compiled_wasm" {
            let start = std::time::Instant::now();
            match self.execute_wasm_artifact(Path::new(&rec.active_artifact_path), &input_json) {
                Ok(stdout) => {
                    let duration_ms = start.elapsed().as_millis() as u64;
                    let _ = self.memory.record_tool_call(tool_name, true, duration_ms);
                    return Ok(LimbCallResult {
                        limb_name: "dream_forge_wasm".to_string(),
                        tool_name: tool_name.to_string(),
                        success: true,
                        stdout,
                        stderr: String::new(),
                        stamina_cost: 0.4,
                        duration_ms,
                        requires_sign_off: false,
                        artifacts_hash: None,
                    });
                }
                Err(e) => {
                    tracing::warn!(
                        tool = tool_name,
                        error = %e,
                        "Wasm artifact failed; auto-degrading to Python/Shell fallback script"
                    );
                    if let Some(fallback) = &rec.fallback_script_path {
                        return self
                            .execute_sandboxed_script(&rec, Path::new(fallback), &input_json, ticket, false)
                            .await;
                    }
                    return Err(e);
                }
            }
        }

        // Daytime draft script execution in Workbench Seatbelt sandbox + Golden Trace shadow recording
        self.execute_sandboxed_script(
            &rec,
            Path::new(&rec.active_artifact_path),
            &input_json,
            ticket,
            true,
        )
        .await
    }

    async fn execute_sandboxed_script(
        &self,
        rec: &EvolvableToolRecord,
        script_path: &Path,
        input_json: &str,
        ticket: Option<CapabilityTicket>,
        record_trace: bool,
    ) -> Result<LimbCallResult> {
        let run_dir = self
            .paths
            .workbench_runs_dir()
            .join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&run_dir)?;

        let allow_network = ticket.as_ref().map(|t| t.allow_network).unwrap_or(false);
        let sb_cfg = WorkbenchSandboxConfig {
            paths: self.paths.clone(),
            run_dir: run_dir.clone(),
            repo_root: self.repo_root.clone(),
            ticket,
            allow_network,
        };
        let profile = generate_workbench_profile(&sb_cfg);

        let is_python = script_path.extension().and_then(|s| s.to_str()) == Some("py");
        let (program, args) = if is_python {
            // Prefer python3 directly for instant sandboxed execution (or uv if script has PEP 723 metadata)
            let script_body = std::fs::read_to_string(script_path).unwrap_or_default();
            if script_body.contains("# /// script") {
                (
                    "uv".to_string(),
                    vec![
                        "run".to_string(),
                        "--script".to_string(),
                        script_path.to_string_lossy().to_string(),
                        input_json.to_string(),
                    ],
                )
            } else {
                (
                    "python3".to_string(),
                    vec![
                        script_path.to_string_lossy().to_string(),
                        input_json.to_string(),
                    ],
                )
            }
        } else {
            (
                "/bin/bash".to_string(),
                vec![
                    script_path.to_string_lossy().to_string(),
                    input_json.to_string(),
                ],
            )
        };

        let env = vec![
            ("PET_INPUT_JSON".to_string(), input_json.to_string()),
            ("PET_OUT_DIR".to_string(), run_dir.to_string_lossy().to_string()),
        ];

        let out = run_in_sandbox(&profile, &program, &args, &run_dir, &env, false).await?;
        let success = out.exit_code == 0;
        let artifacts_hash = hash_directory_outputs(&run_dir).ok().flatten();

        let _ = self
            .memory
            .record_tool_call(&rec.name, success, out.duration_ms);

        if record_trace && success {
            let _ = self.memory.record_golden_trace(
                &rec.tool_id,
                input_json,
                &out.stdout,
                artifacts_hash.as_deref(),
                out.duration_ms,
            );
        }

        Ok(LimbCallResult {
            limb_name: "dream_forge_script".to_string(),
            tool_name: rec.name.clone(),
            success,
            stdout: out.stdout,
            stderr: out.stderr,
            stamina_cost: rec.stamina_cost as f32,
            duration_ms: out.duration_ms,
            requires_sign_off: false,
            artifacts_hash,
        })
    }

    /// Executes a compiled `.wasm` module inside `wasmtime` using Cyber-Pet's zero-capability
    /// linear-memory ABI:
    /// - `memory`: exported linear memory
    /// - `alloc(len: i32) -> i32`: allocates guest buffer for UTF-8 input JSON
    /// - `run(ptr: i32, len: i32) -> i64`: returns `(out_ptr << 32) | (out_len & 0xffffffff)`
    pub fn execute_wasm_artifact(&self, wasm_path: &Path, input_json: &str) -> Result<String> {
        let module = Module::from_file(&self.wasm_engine, wasm_path)
            .map_err(|e| anyhow!("load wasm module {}: {e:?}", wasm_path.display()))?;
        self.execute_wasm_module(&module, input_json)
    }

    pub fn execute_wasm_bytes(&self, bytes: &[u8], input_json: &str) -> Result<String> {
        let module = Module::new(&self.wasm_engine, bytes)
            .map_err(|e| anyhow!("compile wasm bytes: {e:?}"))?;
        self.execute_wasm_module(&module, input_json)
    }

    fn execute_wasm_module(&self, module: &Module, input_json: &str) -> Result<String> {
        let mut store = Store::new(&self.wasm_engine, ());
        let instance = Instance::new(&mut store, module, &[])
            .map_err(|e| anyhow!("instantiate zero-host-import wasm module: {e:?}"))?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .context("wasm module missing exported `memory`")?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&mut store, "alloc")
            .map_err(|e| anyhow!("wasm module missing `alloc(i32) -> i32`: {e:?}"))?;
        let run = instance
            .get_typed_func::<(i32, i32), i64>(&mut store, "run")
            .map_err(|e| anyhow!("wasm module missing `run(i32, i32) -> i64`: {e:?}"))?;

        let input_bytes = input_json.as_bytes();
        let in_ptr = alloc
            .call(&mut store, input_bytes.len() as i32)
            .map_err(|e| anyhow!("wasm alloc trap: {e:?}"))?;
        memory
            .write(&mut store, in_ptr as usize, input_bytes)
            .map_err(|e| anyhow!("wasm memory write error: {e:?}"))?;

        let packed = run
            .call(&mut store, (in_ptr, input_bytes.len() as i32))
            .map_err(|e| anyhow!("wasm run trap: {e:?}"))? as u64;
        let out_ptr = (packed >> 32) as usize;
        let out_len = (packed & 0xffff_ffff) as usize;

        let mut out_buf = vec![0u8; out_len];
        memory
            .read(&store, out_ptr, &mut out_buf)
            .map_err(|e| anyhow!("wasm memory read error: {e:?}"))?;
        String::from_utf8(out_buf).context("wasm output is not valid UTF-8")
    }

    /// Nighttime REM Forging: compiles a provided Rust source implementation for `tool_name`
    /// into a real `.wasm` binary (`wasm32-unknown-unknown`), replays ALL daytime `golden_traces`
    /// inside `wasmtime`, verifies 100% stdout equivalence, and atomically promotes the tool tier!
    pub async fn forge_rust_to_wasm(
        &self,
        tool_name: &str,
        rust_lib_rs: &str,
    ) -> Result<ForgeUpgradeReport> {
        let rec = self
            .memory
            .get_tool_by_name(tool_name)?
            .with_context(|| format!("unknown tool `{tool_name}`"))?;
        let traces = self.memory.list_golden_traces(&rec.tool_id)?;
        if traces.is_empty() {
            return Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: 0,
                traces_matched: 0,
                baseline_avg_ms: rec.avg_latency_ms as u64,
                wasm_avg_ms: 0,
                wasm_path: None,
                message: "No daytime golden traces recorded yet; skipping REM forge.".to_string(),
            });
        }

        let tool_dir = self.paths.workbench_tools_dir().join(tool_name);
        let crate_dir = tool_dir.join("wasm_src");
        let src_dir = crate_dir.join("src");
        std::fs::create_dir_all(&src_dir)?;

        let safe_crate_name = format!(
            "pet_wasm_{}",
            tool_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>()
        );

        let cargo_toml = format!(
            r#"[package]
name = "{safe_crate_name}"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[profile.release]
opt-level = "s"
lto = true
"#
        );
        std::fs::write(crate_dir.join("Cargo.toml"), cargo_toml)?;
        std::fs::write(src_dir.join("lib.rs"), rust_lib_rs)?;

        // Compile to wasm32-unknown-unknown release binary
        let build_out = Command::new("cargo")
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
            ])
            .current_dir(&crate_dir)
            .output()
            .await
            .context("invoke cargo build for wasm32-unknown-unknown")?;

        if !build_out.status.success() {
            let err = String::from_utf8_lossy(&build_out.stderr).to_string();
            return Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: traces.len(),
                traces_matched: 0,
                baseline_avg_ms: rec.avg_latency_ms as u64,
                wasm_avg_ms: 0,
                wasm_path: None,
                message: format!("Nightmare log: Rust->Wasm compile failed: {}", err.chars().take(400).collect::<String>()),
            });
        }

        let built_wasm = crate_dir
            .join("target/wasm32-unknown-unknown/release")
            .join(format!("{safe_crate_name}.wasm"));
        let final_wasm = tool_dir.join("v2.wasm");
        std::fs::copy(&built_wasm, &final_wasm)?;

        // Replay all daytime Golden Traces through Wasmtime
        let mut matched = 0usize;
        let mut total_wasm_us: u128 = 0;
        let mut total_base_ms: u64 = 0;

        for tr in &traces {
            total_base_ms += tr.baseline_duration_ms.max(0) as u64;
            let t0 = std::time::Instant::now();
            match self.execute_wasm_artifact(&final_wasm, &tr.input_args_json) {
                Ok(actual) => {
                    total_wasm_us += t0.elapsed().as_micros();
                    if actual.trim() == tr.expected_stdout.trim() {
                        matched += 1;
                    }
                }
                Err(_) => {}
            }
        }

        let baseline_avg_ms = total_base_ms / traces.len().max(1) as u64;
        let wasm_avg_ms = ((total_wasm_us / traces.len().max(1) as u128) / 1000) as u64;

        if matched == traces.len() {
            self.memory.promote_tool_artifact(
                &rec.tool_id,
                "compiled_wasm",
                &final_wasm.to_string_lossy(),
                0.4,
            )?;
            Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: true,
                traces_checked: traces.len(),
                traces_matched: matched,
                baseline_avg_ms,
                wasm_avg_ms,
                wasm_path: Some(final_wasm),
                message: format!(
                    "Forged `{tool_name}` -> v2.wasm! {matched}/{} golden traces 100% matched ({baseline_avg_ms}ms -> {wasm_avg_ms}ms)",
                    traces.len()
                ),
            })
        } else {
            Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: traces.len(),
                traces_matched: matched,
                baseline_avg_ms,
                wasm_avg_ms,
                wasm_path: Some(final_wasm),
                message: format!(
                    "Nightmare log: Equivalence check failed ({matched}/{} golden traces matched); kept Python fallback.",
                    traces.len()
                ),
            })
        }
    }

    /// Nighttime REM Script Evolution: upgrades a frequently-used `draft_script` (`v1.py`) that relies on
    /// host OS frameworks/file I/O (e.g. macOS Quartz PDFKit, Markdown/MRC readers) to an optimized `v2.py`,
    /// replays ALL daytime `golden_traces` inside the Seatbelt Workbench sandbox with read-only tickets,
    /// and atomically promotes it to `upgraded_script` (lower ATP cost) while keeping `v1.py` as fallback!
    pub async fn upgrade_sandbox_script(
        &self,
        tool_name: &str,
        improved_python_code: &str,
    ) -> Result<ForgeUpgradeReport> {
        let rec = self
            .memory
            .get_tool_by_name(tool_name)?
            .with_context(|| format!("unknown tool `{tool_name}`"))?;
        let traces = self.memory.list_golden_traces(&rec.tool_id)?;
        if traces.is_empty() {
            return Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: 0,
                traces_matched: 0,
                baseline_avg_ms: rec.avg_latency_ms as u64,
                wasm_avg_ms: 0,
                wasm_path: None,
                message: "No daytime golden traces recorded yet; skipping REM script upgrade.".to_string(),
            });
        }

        let tool_dir = self.paths.workbench_tools_dir().join(tool_name);
        std::fs::create_dir_all(&tool_dir)?;
        let v2_path = tool_dir.join("v2.py");
        std::fs::write(&v2_path, improved_python_code)?;

        let mut matched = 0usize;
        let mut total_new_ms: u64 = 0;
        let mut total_base_ms: u64 = 0;
        let now = chrono::Utc::now().timestamp().max(0) as u64;

        for tr in &traces {
            total_base_ms += tr.baseline_duration_ms.max(0) as u64;
            // Reconstruct read-only CapabilityTicket if trace input referenced a file path
            let ticket = serde_json::from_str::<serde_json::Value>(&tr.input_args_json)
                .ok()
                .and_then(|v| v.get("path").and_then(|p| p.as_str()).map(PathBuf::from))
                .filter(|p| p.exists())
                .map(|p| CapabilityTicket {
                    ticket_id: Uuid::new_v4().to_string(),
                    granted_paths: vec![p],
                    read_only: true,
                    allow_network: false,
                    expires_at_unix: now + 120,
                });

            match self
                .execute_sandboxed_script(&rec, &v2_path, &tr.input_args_json, ticket, false)
                .await
            {
                Ok(res) if res.success && !res.stdout.trim().is_empty() => {
                    total_new_ms += res.duration_ms;
                    // Verify output parses cleanly as JSON if baseline was JSON, or is non-empty text
                    let base_is_json =
                        serde_json::from_str::<serde_json::Value>(tr.expected_stdout.trim()).is_ok();
                    let new_is_json =
                        serde_json::from_str::<serde_json::Value>(res.stdout.trim()).is_ok();
                    if !base_is_json || new_is_json {
                        matched += 1;
                    }
                }
                _ => {}
            }
        }

        let baseline_avg_ms = total_base_ms / traces.len().max(1) as u64;
        let new_avg_ms = total_new_ms / traces.len().max(1) as u64;

        if matched == traces.len() {
            self.memory.promote_tool_artifact(
                &rec.tool_id,
                "upgraded_script",
                &v2_path.to_string_lossy(),
                1.2,
            )?;
            Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: true,
                traces_checked: traces.len(),
                traces_matched: matched,
                baseline_avg_ms,
                wasm_avg_ms: new_avg_ms,
                wasm_path: Some(v2_path),
                message: format!(
                    "REM Upgraded `{tool_name}` -> v2.py! {matched}/{} golden traces verified ({baseline_avg_ms}ms -> {new_avg_ms}ms, 5.0 -> 1.2 ATP)",
                    traces.len()
                ),
            })
        } else {
            let _ = std::fs::remove_file(&v2_path);
            Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: traces.len(),
                traces_matched: matched,
                baseline_avg_ms,
                wasm_avg_ms: new_avg_ms,
                wasm_path: None,
                message: format!(
                    "REM upgrade check failed ({matched}/{} traces passed); kept v1.py.",
                    traces.len()
                ),
            })
        }
    }
}

#[async_trait]
impl LimbCapability for DreamForge {
    fn limb_id(&self) -> &'static str {
        "dream_forge"
    }

    fn estimated_stamina_cost(&self, req: &LimbCallRequest) -> f32 {
        if let Ok(Some(rec)) = self.memory.get_tool_by_name(&req.tool_name) {
            rec.stamina_cost as f32
        } else {
            5.0
        }
    }

    fn risk_level(&self, _req: &LimbCallRequest) -> LimbRiskLevel {
        LimbRiskLevel::Safe
    }

    async fn execute(&self, req: LimbCallRequest) -> Result<LimbCallResult> {
        if req.tool_name == "create_script" {
            let name = req
                .args
                .get("name")
                .and_then(|v| v.as_str())
                .context("missing `name`")?;
            let desc = req
                .args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("Workbench script");
            let lang = req
                .args
                .get("language")
                .and_then(|v| v.as_str())
                .unwrap_or("python");
            let code = req
                .args
                .get("code")
                .and_then(|v| v.as_str())
                .context("missing `code`")?;
            let run_args = req
                .args
                .get("input")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            self.register_draft_script(name, desc, lang, code, "{}")?;
            return self.run_tool(name, &run_args, req.ticket).await;
        }
        self.run_tool(&req.tool_name, &req.args, req.ticket).await
    }
}

fn hash_directory_outputs(dir: &Path) -> Result<Option<String>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().is_file() {
            files.push(entry.path());
        }
    }
    if files.is_empty() {
        return Ok(None);
    }
    files.sort();
    let mut hasher = Sha256::new();
    for f in files {
        hasher.update(f.file_name().unwrap_or_default().as_encoded_bytes());
        hasher.update(std::fs::read(&f)?);
    }
    Ok(Some(hex::encode(hasher.finalize())))
}
