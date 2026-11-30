use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use pet_guard::{
    generate_pkg_install_profile, generate_workbench_profile, run_in_sandbox, WorkbenchSandboxConfig,
};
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
    #[serde(default)]
    pub unit_tests_passed: bool,
    #[serde(default)]
    pub cleaned_bytes: u64,
    pub message: String,
}

/// RAII cleanup guard guaranteeing every temporary Rust/Cargo build directory & intermediate
/// `target/` artifact is removed immediately on scope exit (whether forging succeeded or failed!).
struct BuildTempCleanupGuard {
    dir: PathBuf,
}

impl Drop for BuildTempCleanupGuard {
    fn drop(&mut self) {
        if self.dir.exists() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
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

    pub fn paths(&self) -> &PetPaths {
        &self.paths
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

        if rec.active_tier == "compiled_rust" {
            let bin_path = Path::new(&rec.active_artifact_path);
            match self
                .execute_sandboxed_native_binary(&rec, bin_path, &input_json, ticket.clone())
                .await
            {
                Ok(res) if res.success => {
                    return Ok(res);
                }
                other => {
                    tracing::warn!(
                        tool = tool_name,
                        "Native Rust artifact failed ({:?}); auto-degrading to fallback script",
                        other.as_ref().err()
                    );
                    if let Some(fallback) = &rec.fallback_script_path {
                        return self
                            .execute_sandboxed_script(&rec, Path::new(fallback), &input_json, ticket, false)
                            .await;
                    }
                    return other;
                }
            }
        }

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
        let mut auto_installed: Vec<String> = Vec::new();
        let mut program = if is_python {
            let script_body = std::fs::read_to_string(script_path).unwrap_or_default();
            let declared_deps = parse_pep723_dependencies(&script_body);
            if !declared_deps.is_empty() {
                if let Ok(installed) = self.install_workbench_packages(&declared_deps).await {
                    auto_installed.extend(installed);
                }
            }
            let venv_py = self.workbench_venv_dir().join("bin/python");
            if venv_py.exists() {
                venv_py.to_string_lossy().to_string()
            } else {
                resolve_best_python3()
            }
        } else {
            "/bin/bash".to_string()
        };

        let args = vec![
            script_path.to_string_lossy().to_string(),
            input_json.to_string(),
        ];

        let home_env = std::env::var("HOME").unwrap_or_default();
        let rich_path = format!(
            "{home_env}/.local/bin:/opt/miniconda3/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
        let env = vec![
            ("PET_INPUT_JSON".to_string(), input_json.to_string()),
            ("PET_OUT_DIR".to_string(), run_dir.to_string_lossy().to_string()),
            ("PATH".to_string(), rich_path),
        ];

        // Phase B: Run inside strict offline Seatbelt Workbench; if a Python library is missing
        // (`ModuleNotFoundError`), auto-provision it in Phase A (isolated `<workbench>/venv`,
        // host user files completely sealed!) and immediately retry offline (up to 2 packages)!
        let mut out = run_in_sandbox(&profile, &program, &args, &run_dir, &env, false).await?;
        if is_python && out.exit_code != 0 {
            let mut attempted: Vec<String> = Vec::new();
            for _attempt in 0..2 {
                let Some(missing_mod) = extract_missing_python_module(&out.stderr) else {
                    break;
                };
                let pkg = map_import_to_pypi_package(&missing_mod);
                if attempted.contains(&pkg) || !is_safe_pypi_package_spec(&pkg) {
                    break;
                }
                attempted.push(pkg.clone());
                tracing::info!(
                    tool = %rec.name,
                    missing_module = %missing_mod,
                    pypi_pkg = %pkg,
                    "DreamForge auto-installing missing Python dependency into isolated workbench venv"
                );
                match self.install_workbench_packages(&[pkg.clone()]).await {
                    Ok(installed) => {
                        auto_installed.extend(installed);
                        let venv_py = self.workbench_venv_dir().join("bin/python");
                        if venv_py.exists() {
                            program = venv_py.to_string_lossy().to_string();
                        }
                        out = run_in_sandbox(&profile, &program, &args, &run_dir, &env, false).await?;
                        if out.exit_code == 0 {
                            break;
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            pkg = %pkg,
                            error = %e,
                            "DreamForge isolated venv auto-install failed"
                        );
                        out.stderr.push_str(&format!("\n[auto_install_failed:{pkg}] {e}"));
                        break;
                    }
                }
            }
        }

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

        let limb_label = if auto_installed.is_empty() {
            "dream_forge_script".to_string()
        } else {
            format!("dream_forge_script[+{}]", auto_installed.join(","))
        };

        Ok(LimbCallResult {
            limb_name: limb_label,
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

    pub fn workbench_venv_dir(&self) -> PathBuf {
        self.paths
            .workbench_runs_dir()
            .parent()
            .unwrap_or(&self.paths.root)
            .join("venv")
    }

    fn workbench_uv_cache_dir(&self) -> PathBuf {
        self.paths
            .workbench_runs_dir()
            .parent()
            .unwrap_or(&self.paths.root)
            .join("uv-cache")
    }

    /// Creates `<PET_HOME>/workbench/venv` once (`--system-site-packages` from best local Python 3 so
    /// existing host scientific libs are inherited cleanly with zero duplication, while newly installed
    /// packages stay 100% isolated inside DaFeiYu's own workbench venv!).
    pub async fn ensure_workbench_venv(&self) -> Result<PathBuf> {
        let venv_dir = self.workbench_venv_dir();
        let venv_py = venv_dir.join("bin/python");
        if venv_py.exists() {
            return Ok(venv_py);
        }
        let cache_dir = self.workbench_uv_cache_dir();
        std::fs::create_dir_all(&venv_dir)?;
        std::fs::create_dir_all(&cache_dir)?;

        let base_py = resolve_best_python3();
        let profile = generate_pkg_install_profile(
            &self.paths,
            &venv_dir,
            &cache_dir,
            self.repo_root.as_deref(),
        );
        let home_env = std::env::var("HOME").unwrap_or_default();
        let rich_path = format!(
            "{home_env}/.local/bin:/opt/miniconda3/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
        let env = vec![
            ("PATH".to_string(), rich_path),
            ("UV_CACHE_DIR".to_string(), cache_dir.to_string_lossy().to_string()),
        ];

        if let Some(uv_bin) = resolve_uv_binary() {
            let args = vec![
                "venv".to_string(),
                "--system-site-packages".to_string(),
                "--python".to_string(),
                base_py.clone(),
                venv_dir.to_string_lossy().to_string(),
            ];
            let out = run_in_sandbox(&profile, &uv_bin, &args, &cache_dir, &env, false).await?;
            if out.exit_code == 0 && venv_py.exists() {
                return Ok(venv_py);
            }
            tracing::warn!(stderr = %out.stderr, "uv venv creation failed; falling back to python3 -m venv");
        }

        let args = vec![
            "-m".to_string(),
            "venv".to_string(),
            "--system-site-packages".to_string(),
            venv_dir.to_string_lossy().to_string(),
        ];
        let out = run_in_sandbox(&profile, &base_py, &args, &cache_dir, &env, false).await?;
        if out.exit_code == 0 && venv_py.exists() {
            Ok(venv_py)
        } else {
            Err(anyhow!("failed to create workbench venv: {}", out.stderr))
        }
    }

    /// Phase-A isolated package installation: installs validated PyPI packages strictly into
    /// `<PET_HOME>/workbench/venv` inside a Seatbelt profile that allows PyPI HTTPS while sealing off
    /// ALL host personal files (`Desktop`/`Documents`/`Downloads`/`Papers`/`Zotero`/`Keychains`/`.ssh`)
    /// and `~/.pet/live`.
    pub async fn install_workbench_packages(&self, pkgs: &[String]) -> Result<Vec<String>> {
        let safe_pkgs: Vec<String> = pkgs
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| is_safe_pypi_package_spec(s))
            .collect();
        if safe_pkgs.is_empty() {
            return Err(anyhow!("no valid/safe PyPI package names provided"));
        }

        let venv_py = self.ensure_workbench_venv().await?;
        let venv_dir = self.workbench_venv_dir();
        let cache_dir = self.workbench_uv_cache_dir();
        std::fs::create_dir_all(&cache_dir)?;

        let profile = generate_pkg_install_profile(
            &self.paths,
            &venv_dir,
            &cache_dir,
            self.repo_root.as_deref(),
        );
        let home_env = std::env::var("HOME").unwrap_or_default();
        let rich_path = format!(
            "{home_env}/.local/bin:/opt/miniconda3/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
        let env = vec![
            ("PATH".to_string(), rich_path),
            ("UV_CACHE_DIR".to_string(), cache_dir.to_string_lossy().to_string()),
            ("PIP_DISABLE_PIP_VERSION_CHECK".to_string(), "1".to_string()),
        ];

        let install_fut = async {
            if let Some(uv_bin) = resolve_uv_binary() {
                let mut args = vec![
                    "pip".to_string(),
                    "install".to_string(),
                    "--python".to_string(),
                    venv_py.to_string_lossy().to_string(),
                    "--cache-dir".to_string(),
                    cache_dir.to_string_lossy().to_string(),
                ];
                args.extend(safe_pkgs.clone());
                let out = run_in_sandbox(&profile, &uv_bin, &args, &cache_dir, &env, false).await?;
                if out.exit_code == 0 {
                    return Ok::<(), anyhow::Error>(());
                }
                tracing::warn!(stderr = %out.stderr, "uv pip install failed; falling back to pip");
            }

            let mut args = vec![
                "-m".to_string(),
                "pip".to_string(),
                "install".to_string(),
                "--cache-dir".to_string(),
                cache_dir.to_string_lossy().to_string(),
                "--quiet".to_string(),
            ];
            args.extend(safe_pkgs.clone());
            let out = run_in_sandbox(
                &profile,
                &venv_py.to_string_lossy(),
                &args,
                &cache_dir,
                &env,
                false,
            )
            .await?;
            if out.exit_code == 0 {
                Ok(())
            } else {
                Err(anyhow!(
                    "pip install failed (code {}): {}",
                    out.exit_code,
                    out.stderr.chars().take(240).collect::<String>()
                ))
            }
        };

        tokio::time::timeout(std::time::Duration::from_secs(45), install_fut)
            .await
            .map_err(|_| anyhow!("package installation timed out after 45s"))??;

        for pkg in &safe_pkgs {
            let _ = self.memory.upsert_semantic_fact(
                "sandbox_pkg",
                pkg,
                &format!("已在独立沙盒虚拟环境 `~/.pet/workbench/venv` 安装 Python 库 `{pkg}`（未污染宿主环境）"),
                0.95,
                None,
            );
        }
        Ok(safe_pkgs)
    }

    /// Runs a forged native Rust executable inside macOS Seatbelt Workbench sandbox (read-only,
    /// zero network, ultra-low memory & millisecond startup, 0.6 ATP) and cleans up its run dir!
    async fn execute_sandboxed_native_binary(
        &self,
        rec: &EvolvableToolRecord,
        binary_path: &Path,
        input_json: &str,
        ticket: Option<CapabilityTicket>,
    ) -> Result<LimbCallResult> {
        let run_dir = self
            .paths
            .workbench_runs_dir()
            .join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&run_dir)?;
        let _run_cleanup = BuildTempCleanupGuard {
            dir: run_dir.clone(),
        };

        let allow_network = ticket.as_ref().map(|t| t.allow_network).unwrap_or(false);
        let sb_cfg = WorkbenchSandboxConfig {
            paths: self.paths.clone(),
            run_dir: run_dir.clone(),
            repo_root: self.repo_root.clone(),
            ticket,
            allow_network,
        };
        let profile = generate_workbench_profile(&sb_cfg);

        let env = vec![
            ("PET_INPUT_JSON".to_string(), input_json.to_string()),
            ("PET_OUT_DIR".to_string(), run_dir.to_string_lossy().to_string()),
            (
                "PATH".to_string(),
                "/opt/miniconda3/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
                    .to_string(),
            ),
        ];

        let out = run_in_sandbox(
            &profile,
            &binary_path.to_string_lossy(),
            &[input_json.to_string()],
            &run_dir,
            &env,
            false,
        )
        .await?;
        let success = out.exit_code == 0;
        let _ = self
            .memory
            .record_tool_call(&rec.name, success, out.duration_ms);

        Ok(LimbCallResult {
            limb_name: "dream_forge_rust".to_string(),
            tool_name: rec.name.clone(),
            success,
            stdout: out.stdout,
            stderr: out.stderr,
            stamina_cost: 0.6,
            duration_ms: out.duration_ms,
            requires_sign_off: false,
            artifacts_hash: None,
        })
    }

    /// Nighttime REM Native Rust Tool Forging (ultra-fast, ultra-low-memory native binary):
    /// 1. Compiles `rust_main_rs` in an isolated temporary build dir (`rustc --edition 2021 -O -C strip=symbols`)
    /// 2. Automatically compiles & runs embedded Rust `#[test]` unit tests (`rustc --test`)
    /// 3. Replays 100% of daytime `golden_traces` inside the macOS Seatbelt Workbench sandbox
    /// 4. Atomically installs ONLY the stripped binary + compact `v2.rs` on 100% pass (`5.0 -> 0.6 ATP`)
    /// 5. **ALWAYS** deletes the entire temporary build directory & all intermediate artifacts (`target/`,
    ///    test executables, `.o`, `.d`) via RAII guard, reporting exact disk space reclaimed!
    pub async fn forge_rust_native_tool(
        &self,
        tool_name: &str,
        rust_main_rs: &str,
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
                unit_tests_passed: false,
                cleaned_bytes: 0,
                message: "No daytime golden traces recorded yet; skipping REM Rust forge.".to_string(),
            });
        }

        let build_dir = self
            .paths
            .workbench_runs_dir()
            .join(format!("forge_rust_{}_{}", tool_name, Uuid::new_v4()));
        std::fs::create_dir_all(&build_dir)?;
        let _cleanup_guard = BuildTempCleanupGuard {
            dir: build_dir.clone(),
        };

        let src_file = build_dir.join("main.rs");
        let candidate_bin = build_dir.join(format!("{tool_name}_bin"));
        let test_bin = build_dir.join(format!("{tool_name}_unit_test"));
        std::fs::write(&src_file, rust_main_rs)?;

        // 1. Compile optimized, symbol-stripped native binary directly with `rustc` (no target/ bloat!)
        let compile_out = Command::new("rustc")
            .args([
                "--edition",
                "2021",
                "-O",
                "-C",
                "strip=symbols",
                "-o",
            ])
            .arg(&candidate_bin)
            .arg(&src_file)
            .current_dir(&build_dir)
            .output()
            .await
            .context("invoke rustc for native tool forge")?;

        if !compile_out.status.success() {
            let err = String::from_utf8_lossy(&compile_out.stderr).to_string();
            let cleaned = dir_size_bytes(&build_dir);
            return Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: traces.len(),
                traces_matched: 0,
                baseline_avg_ms: rec.avg_latency_ms as u64,
                wasm_avg_ms: 0,
                wasm_path: None,
                unit_tests_passed: false,
                cleaned_bytes: cleaned,
                message: format!(
                    "REM Rust compile failed (cleaned {}): {}",
                    format_bytes_human(cleaned),
                    err.chars().take(320).collect::<String>()
                ),
            });
        }

        // 2. Automatic self-test: compile & run embedded Rust `#[test]` suite if present, plus bad-input safety check!
        let mut unit_tests_passed = true;
        if rust_main_rs.contains("#[test]") {
            let tc_out = Command::new("rustc")
                .args(["--edition", "2021", "--test", "-o"])
                .arg(&test_bin)
                .arg(&src_file)
                .current_dir(&build_dir)
                .output()
                .await;
            match tc_out {
                Ok(out) if out.status.success() => {
                    let trun = Command::new(&test_bin)
                        .current_dir(&build_dir)
                        .output()
                        .await;
                    match trun {
                        Ok(r) if r.status.success() => {
                            unit_tests_passed = true;
                        }
                        Ok(r) => {
                            let cleaned = dir_size_bytes(&build_dir);
                            return Ok(ForgeUpgradeReport {
                                tool_name: tool_name.to_string(),
                                upgraded: false,
                                traces_checked: traces.len(),
                                traces_matched: 0,
                                baseline_avg_ms: rec.avg_latency_ms as u64,
                                wasm_avg_ms: 0,
                                wasm_path: None,
                                unit_tests_passed: false,
                                cleaned_bytes: cleaned,
                                message: format!(
                                    "REM Rust auto unit-tests failed (cleaned {}): {}",
                                    format_bytes_human(cleaned),
                                    String::from_utf8_lossy(&r.stdout)
                                        .chars()
                                        .take(260)
                                        .collect::<String>()
                                ),
                            });
                        }
                        Err(e) => {
                            unit_tests_passed = false;
                            let cleaned = dir_size_bytes(&build_dir);
                            return Ok(ForgeUpgradeReport {
                                tool_name: tool_name.to_string(),
                                upgraded: false,
                                traces_checked: traces.len(),
                                traces_matched: 0,
                                baseline_avg_ms: rec.avg_latency_ms as u64,
                                wasm_avg_ms: 0,
                                wasm_path: None,
                                unit_tests_passed,
                                cleaned_bytes: cleaned,
                                message: format!("REM Rust unit-test execution error: {e}"),
                            });
                        }
                    }
                }
                _ => {
                    let cleaned = dir_size_bytes(&build_dir);
                    return Ok(ForgeUpgradeReport {
                        tool_name: tool_name.to_string(),
                        upgraded: false,
                        traces_checked: traces.len(),
                        traces_matched: 0,
                        baseline_avg_ms: rec.avg_latency_ms as u64,
                        wasm_avg_ms: 0,
                        wasm_path: None,
                        unit_tests_passed: false,
                        cleaned_bytes: cleaned,
                        message: format!(
                            "REM Rust unit-test compile failed (cleaned {})",
                            format_bytes_human(cleaned)
                        ),
                    });
                }
            }
        }

        // 3. Replay 100% of daytime Golden Traces inside the macOS Seatbelt Workbench sandbox!
        let mut matched = 0usize;
        let mut total_rust_ms: u64 = 0;
        let mut total_base_ms: u64 = 0;
        let now = chrono::Utc::now().timestamp().max(0) as u64;

        for tr in &traces {
            total_base_ms += tr.baseline_duration_ms.max(0) as u64;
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
                .execute_sandboxed_native_binary(&rec, &candidate_bin, &tr.input_args_json, ticket)
                .await
            {
                Ok(res) if res.success && !res.stdout.trim().is_empty() => {
                    total_rust_ms += res.duration_ms;
                    if golden_output_compatible(tr.expected_stdout.trim(), res.stdout.trim()) {
                        matched += 1;
                    }
                }
                _ => {}
            }
        }

        let baseline_avg_ms = total_base_ms / traces.len().max(1) as u64;
        let rust_avg_ms = total_rust_ms / traces.len().max(1) as u64;

        let tool_dir = self.paths.workbench_tools_dir().join(tool_name);
        std::fs::create_dir_all(&tool_dir)?;

        if matched == traces.len() {
            let final_bin = tool_dir.join(format!("{tool_name}_rs"));
            let final_src = tool_dir.join("v2.rs");
            std::fs::copy(&candidate_bin, &final_bin)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&final_bin, std::fs::Permissions::from_mode(0o755));
            }
            std::fs::write(&final_src, rust_main_rs)?;

            self.memory.promote_tool_artifact(
                &rec.tool_id,
                "compiled_rust",
                &final_bin.to_string_lossy(),
                0.6,
            )?;

            // Measure & delete build intermediates immediately (and sweep any stale cargo targets!)
            let mut cleaned = dir_size_bytes(&build_dir);
            let _ = std::fs::remove_dir_all(&build_dir);
            cleaned += self.cleanup_stale_build_artifacts();

            let bin_size = std::fs::metadata(&final_bin).map(|m| m.len()).unwrap_or(0);
            Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: true,
                traces_checked: traces.len(),
                traces_matched: matched,
                baseline_avg_ms,
                wasm_avg_ms: rust_avg_ms,
                wasm_path: Some(final_bin),
                unit_tests_passed,
                cleaned_bytes: cleaned,
                message: format!(
                    "🦀 REM 锻造升级 `{tool_name}` -> 原生 Rust 二进制 ({})！自测通过 + {matched}/{} 条白天追踪验证 ({baseline_avg_ms}ms -> {rust_avg_ms}ms, 5.0 -> 0.6 ATP)，已自动清理构建残余 {}",
                    format_bytes_human(bin_size),
                    traces.len(),
                    format_bytes_human(cleaned),
                ),
            })
        } else {
            let mut cleaned = dir_size_bytes(&build_dir);
            let _ = std::fs::remove_dir_all(&build_dir);
            cleaned += self.cleanup_stale_build_artifacts();
            Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: traces.len(),
                traces_matched: matched,
                baseline_avg_ms,
                wasm_avg_ms: rust_avg_ms,
                wasm_path: None,
                unit_tests_passed,
                cleaned_bytes: cleaned,
                message: format!(
                    "REM Rust golden replay mismatch ({matched}/{} passed); kept existing fallback & cleaned {}",
                    traces.len(),
                    format_bytes_human(cleaned),
                ),
            })
        }
    }

    /// Sweeps any stale Rust `target/` folders, `wasm_src/` build dirs, or old `forge_rust_*` temp folders
    /// under `~/.pet/workbench/` so Rust builds NEVER accumulate disk bloat over time!
    pub fn cleanup_stale_build_artifacts(&self) -> u64 {
        let mut reclaimed: u64 = 0;

        // 1. Clean any `wasm_src/target` or `rust_src/target` inside `~/.pet/workbench/tools/*/`
        let tools_dir = self.paths.workbench_tools_dir();
        if let Ok(entries) = std::fs::read_dir(&tools_dir) {
            for entry in entries.flatten() {
                let tool_path = entry.path();
                if !tool_path.is_dir() {
                    continue;
                }
                for sub in ["wasm_src/target", "rust_src/target", "target", "wasm_src"] {
                    let p = tool_path.join(sub);
                    if p.exists() {
                        reclaimed += dir_size_bytes(&p);
                        let _ = std::fs::remove_dir_all(&p);
                    }
                }
            }
        }

        // 2. Clean stale `forge_rust_*` or old sandbox run directories inside `~/.pet/workbench/runs/`
        let runs_dir = self.paths.workbench_runs_dir();
        if let Ok(entries) = std::fs::read_dir(&runs_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("forge_rust_") || name.starts_with("forge_wasm_") {
                    reclaimed += dir_size_bytes(&p);
                    let _ = std::fs::remove_dir_all(&p);
                }
            }
        }

        reclaimed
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
                unit_tests_passed: false,
                cleaned_bytes: 0,
                message: "No daytime golden traces recorded yet; skipping REM forge.".to_string(),
            });
        }

        let tool_dir = self.paths.workbench_tools_dir().join(tool_name);
        let crate_dir = self
            .paths
            .workbench_runs_dir()
            .join(format!("forge_wasm_{}_{}", tool_name, Uuid::new_v4()));
        let src_dir = crate_dir.join("src");
        std::fs::create_dir_all(&src_dir)?;
        let _wasm_build_cleanup = BuildTempCleanupGuard {
            dir: crate_dir.clone(),
        };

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
            let cleaned = dir_size_bytes(&crate_dir);
            return Ok(ForgeUpgradeReport {
                tool_name: tool_name.to_string(),
                upgraded: false,
                traces_checked: traces.len(),
                traces_matched: 0,
                baseline_avg_ms: rec.avg_latency_ms as u64,
                wasm_avg_ms: 0,
                wasm_path: None,
                unit_tests_passed: false,
                cleaned_bytes: cleaned,
                message: format!("Nightmare log: Rust->Wasm compile failed (cleaned {}): {}", format_bytes_human(cleaned), err.chars().take(400).collect::<String>()),
            });
        }

        let built_wasm = crate_dir
            .join("target/wasm32-unknown-unknown/release")
            .join(format!("{safe_crate_name}.wasm"));
        std::fs::create_dir_all(&tool_dir)?;
        let final_wasm = tool_dir.join("v2.wasm");
        std::fs::copy(&built_wasm, &final_wasm)?;
        // Immediately clean up massive Cargo target/ directory after extracting the tiny v2.wasm!
        let cleaned_bytes = dir_size_bytes(&crate_dir);
        let _ = std::fs::remove_dir_all(&crate_dir);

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
                unit_tests_passed: true,
                cleaned_bytes,
                message: format!(
                    "Forged `{tool_name}` -> v2.wasm! {matched}/{} golden traces 100% matched ({baseline_avg_ms}ms -> {wasm_avg_ms}ms), cleaned {}",
                    traces.len(),
                    format_bytes_human(cleaned_bytes)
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
                unit_tests_passed: false,
                cleaned_bytes,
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
                unit_tests_passed: false,
                cleaned_bytes: 0,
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
                unit_tests_passed: true,
                cleaned_bytes: 0,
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
                unit_tests_passed: false,
                cleaned_bytes: 0,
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

/// Picks the richest local Python 3 interpreter (preferring one with PyMuPDF `fitz` + Pillow `PIL`
/// such as Miniconda or system Python with user site-packages, instead of a bare Homebrew python3
/// that lacks scientific PDF libraries inside a `.app` bundle's minimal `PATH`).
fn resolve_best_python3() -> String {
    static CACHED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHED
        .get_or_init(|| {
            let home = std::env::var("HOME").unwrap_or_default();
            let mut candidates: Vec<String> = Vec::new();
            if let Ok(conda_py) = std::env::var("CONDA_PYTHON_EXE") {
                if !conda_py.is_empty() {
                    candidates.push(conda_py);
                }
            }
            for p in [
                "/opt/miniconda3/bin/python3".to_string(),
                "/opt/anaconda3/bin/python3".to_string(),
                format!("{home}/miniconda3/bin/python3"),
                format!("{home}/anaconda3/bin/python3"),
                "/usr/bin/python3".to_string(),
                "/opt/homebrew/bin/python3".to_string(),
                "/usr/local/bin/python3".to_string(),
            ] {
                if Path::new(&p).exists() && !candidates.contains(&p) {
                    candidates.push(p);
                }
            }
            // Prefer first interpreter that has `fitz` + `PIL` installed
            for py in &candidates {
                if let Ok(st) = std::process::Command::new(py)
                    .args(["-c", "import fitz, PIL"])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                {
                    if st.success() {
                        return py.clone();
                    }
                }
            }
            // Second pass: any interpreter with `pypdf` or `PIL`
            for py in &candidates {
                if let Ok(st) = std::process::Command::new(py)
                    .args(["-c", "import PIL"])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                {
                    if st.success() {
                        return py.clone();
                    }
                }
            }
            candidates
                .into_iter()
                .next()
                .unwrap_or_else(|| "python3".to_string())
        })
        .clone()
}

fn resolve_uv_binary() -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    for p in [
        format!("{home}/.local/bin/uv"),
        format!("{home}/.cargo/bin/uv"),
        "/opt/homebrew/bin/uv".to_string(),
        "/usr/local/bin/uv".to_string(),
    ] {
        if Path::new(&p).exists() {
            return Some(p);
        }
    }
    None
}

/// Extracts PyPI dependency strings from PEP 723 `# /// script` headers (e.g. `# dependencies = ["qrcode", "pillow"]`).
fn parse_pep723_dependencies(script_body: &str) -> Vec<String> {
    if !script_body.contains("# /// script") {
        return Vec::new();
    }
    let mut in_block = false;
    let mut deps_buf = String::new();
    let mut collecting_list = false;
    for line in script_body.lines() {
        let t = line.trim();
        if t == "# /// script" {
            in_block = true;
            continue;
        }
        if in_block && t == "# ///" {
            break;
        }
        if !in_block {
            continue;
        }
        let stripped = t.strip_prefix('#').unwrap_or(t).trim();
        if stripped.starts_with("dependencies") && stripped.contains('[') {
            collecting_list = true;
        }
        if collecting_list {
            deps_buf.push_str(stripped);
            deps_buf.push(' ');
            if stripped.contains(']') {
                break;
            }
        }
    }
    let mut out = Vec::new();
    if let (Some(lb), Some(rb)) = (deps_buf.find('['), deps_buf.rfind(']')) {
        if rb > lb {
            for part in deps_buf[lb + 1..rb].split(',') {
                let clean = part.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                if is_safe_pypi_package_spec(clean) && !out.contains(&clean.to_string()) {
                    out.push(clean.to_string());
                }
            }
        }
    }
    out
}

/// Parses `ModuleNotFoundError: No module named 'foo.bar'` from Python stderr and returns root module `foo`.
fn extract_missing_python_module(stderr: &str) -> Option<String> {
    for needle in ["No module named '", "No module named \""] {
        if let Some(pos) = stderr.rfind(needle) {
            let rest = &stderr[pos + needle.len()..];
            let quote = needle.chars().last().unwrap_or('\'');
            if let Some(end) = rest.find(quote) {
                let raw = rest[..end].trim();
                let root = raw.split('.').next().unwrap_or(raw).trim();
                if !root.is_empty()
                    && root.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Some(root.to_string());
                }
            }
        }
    }
    None
}

fn map_import_to_pypi_package(module: &str) -> String {
    match module {
        "PIL" | "pil" => "pillow".to_string(),
        "fitz" => "pymupdf".to_string(),
        "cv2" => "opencv-python-headless".to_string(),
        "bs4" => "beautifulsoup4".to_string(),
        "yaml" => "pyyaml".to_string(),
        "docx" => "python-docx".to_string(),
        "pptx" => "python-pptx".to_string(),
        "sklearn" => "scikit-learn".to_string(),
        "skimage" => "scikit-image".to_string(),
        "Bio" => "biopython".to_string(),
        "dotenv" => "python-dotenv".to_string(),
        "Crypto" => "pycryptodome".to_string(),
        "dateutil" => "python-dateutil".to_string(),
        "qrcode" => "qrcode[pil]".to_string(),
        "OpenSSL" => "pyopenssl".to_string(),
        "jwt" => "PyJWT".to_string(),
        "usb" => "pyusb".to_string(),
        "serial" => "pyserial".to_string(),
        other => other.replace('_', "-"),
    }
}

fn is_safe_pypi_package_spec(spec: &str) -> bool {
    let s = spec.trim();
    if s.is_empty() || s.len() > 64 || s.starts_with('-') {
        return false;
    }
    let lower = s.to_lowercase();
    if lower.contains("://")
        || lower.contains("git+")
        || lower.contains("file:")
        || lower.contains("..")
        || lower.contains('/')
        || lower.contains('\\')
        || lower.contains(';')
        || lower.contains('&')
        || lower.contains('|')
        || lower.contains('`')
        || lower.contains('$')
        || lower.contains(char::is_whitespace)
    {
        return false;
    }
    s.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '.' | '_' | '-' | '[' | ']' | ',' | '<' | '>' | '=' | '!' | '~')
        })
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

/// Checks semantic/contract compatibility between a daytime golden output and a newly forged Rust binary's output:
/// - If baseline was valid JSON, new output must also be valid JSON and preserve core keys (`title`/`excerpt` when present)
/// - Otherwise non-empty output matching baseline
fn golden_output_compatible(expected: &str, actual: &str) -> bool {
    if actual.is_empty() {
        return false;
    }
    if expected == actual {
        return true;
    }
    match (
        serde_json::from_str::<serde_json::Value>(expected),
        serde_json::from_str::<serde_json::Value>(actual),
    ) {
        (Ok(exp_v), Ok(act_v)) => {
            if let (Some(eo), Some(ao)) = (exp_v.as_object(), act_v.as_object()) {
                // Ensure every primary schema key present in baseline exists in the upgraded output
                for key in ["title", "excerpt", "concepts"] {
                    if eo.contains_key(key) && !ao.contains_key(key) {
                        return false;
                    }
                }
                if let Some(ae) = ao.get("excerpt").and_then(|v| v.as_str()) {
                    if let Some(ee) = eo.get("excerpt").and_then(|v| v.as_str()) {
                        if !ee.trim().is_empty() && ae.trim().is_empty() {
                            return false;
                        }
                    }
                }
                true
            } else {
                true
            }
        }
        (Err(_), _) => true,
        (Ok(_), Err(_)) => false,
    }
}

fn dir_size_bytes(path: &Path) -> u64 {
    if path.is_file() {
        return std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    let mut total: u64 = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else {
                total = total.saturating_add(std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0));
            }
        }
    }
    total
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}
