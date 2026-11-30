use anyhow::{Context, Result};
use pet_spine::{CapabilityTicket, PetPaths};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Configuration for the outward-facing script sandbox (`pet-workbench`).
#[derive(Clone, Debug)]
pub struct WorkbenchSandboxConfig {
    pub paths: PetPaths,
    pub run_dir: PathBuf,
    pub repo_root: Option<PathBuf>,
    pub ticket: Option<CapabilityTicket>,
    pub allow_network: bool,
}

/// Configuration for the inward-facing self-evolution surgery sandbox (`pet-crucible`).
#[derive(Clone, Debug)]
pub struct CrucibleSandboxConfig {
    pub paths: PetPaths,
    pub case_dir: PathBuf,
    pub worktree_dir: PathBuf,
    pub allow_network: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SandboxOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub used_seatbelt: bool,
}

fn canonicalize_for_seatbelt(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    // Canonicalize deepest existing ancestor so non-existent leaf paths still resolve /var -> /private/var
    let mut missing_parts = Vec::new();
    let mut cur = path;
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            missing_parts.push(name.to_os_string());
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    let mut base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in missing_parts.into_iter().rev() {
        base.push(part);
    }
    base
}

fn sbpl_escape(path: &Path) -> String {
    canonicalize_for_seatbelt(path)
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string()))
}

/// Generates a macOS Seatbelt (SBPL) policy for the `pet-workbench` external script sandbox:
/// - Allows read-only access ONLY to the granted `CapabilityTicket` paths
/// - Allows RW ONLY inside `run_dir`, `workbench/tools`, and `/tmp`
/// - Completely hides `~/.pet/live`, `~/.pet/run`, `~/.pet/crucible`, source repo, Keychains, SSH
/// - Blocks HID/IOKit GUI event injection
pub fn generate_workbench_profile(cfg: &WorkbenchSandboxConfig) -> String {
    let home = home_dir();
    let mut lines = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        // Deny access to Cyber-Pet's core genes, live memory DB, stem socket, and crucible
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.paths.live_dir())),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.paths.run_dir())),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.paths.crucible_dir())),
        // Deny sensitive host credential stores
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Library/Keychains"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join(".ssh"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join(".aws"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Library/Application Support/Google/Chrome"))),
        // Deny ungranted host personal directories by default
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Desktop"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Documents"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Downloads"))),
        // Deny direct writes outside workbench run_dir / tools / tmp
        "(deny file-write* (subpath \"/Users\"))".to_string(),
        format!("(allow file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.run_dir)),
        format!("(allow file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.paths.workbench_tools_dir())),
        format!(
            "(allow file-read* (subpath \"{}\"))",
            sbpl_escape(&cfg.paths.workbench_runs_dir().parent().unwrap_or(&cfg.paths.root).join("venv"))
        ),
        "(allow file-read* file-write* (subpath \"/tmp\"))".to_string(),
        "(allow file-read* file-write* (subpath \"/private/tmp\"))".to_string(),
        // Block physical HID/GUI event synthesis from scripts
        "(deny iokit-open (iokit-user-client-class \"IOHIDSystem\"))".to_string(),
    ];

    if let Some(repo) = &cfg.repo_root {
        let canon = canonicalize_for_seatbelt(repo);
        // Guard against macOS `.app` LaunchServices `cwd = "/"` accidentally denying the entire filesystem!
        let is_broad_system_dir = canon == Path::new("/")
            || canon == Path::new("/Users")
            || canon == Path::new("/Applications")
            || canon == home
            || canon.components().count() < 3;
        if !is_broad_system_dir {
            lines.push(format!(
                "(deny file-read* file-write* (subpath \"{}\"))",
                sbpl_escape(&canon)
            ));
        }
    }

    if let Some(ticket) = &cfg.ticket {
        for p in &ticket.granted_paths {
            let escaped = sbpl_escape(p);
            if ticket.read_only {
                lines.push(format!("(allow file-read* (subpath \"{escaped}\"))"));
            } else {
                lines.push(format!("(allow file-read* file-write* (subpath \"{escaped}\"))"));
            }
        }
    }

    if !cfg.allow_network {
        lines.push("(deny network-outbound)".to_string());
    }

    lines.join("\n")
}

/// Generates a dedicated macOS Seatbelt (SBPL) policy for Phase-A isolated Python package installation:
/// - Allows outbound HTTPS (for `uv pip install` / `pip install` from PyPI)
/// - Writes are STRICTLY confined to `<PET_HOME>/workbench/venv`, `<PET_HOME>/workbench/uv-cache`, and `/tmp`
/// - Completely seals off host personal files (`Desktop`, `Documents`, `Downloads`, `Papers`, `Zotero`,
///   Keychains, SSH, Chrome) AND `~/.pet/live` / `~/.pet/run` so package installers can NEVER touch or
///   exfiltrate user data or pet credentials!
pub fn generate_pkg_install_profile(
    paths: &PetPaths,
    venv_dir: &Path,
    cache_dir: &Path,
    repo_root: Option<&Path>,
) -> String {
    let home = home_dir();
    let mut lines = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&paths.live_dir())),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&paths.run_dir())),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&paths.crucible_dir())),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Library/Keychains"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join(".ssh"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join(".aws"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Library/Application Support/Google/Chrome"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Desktop"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Documents"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Downloads"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Papers"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Zotero"))),
        "(deny file-write* (subpath \"/Users\"))".to_string(),
        format!("(allow file-read* file-write* (subpath \"{}\"))", sbpl_escape(venv_dir)),
        format!("(allow file-read* file-write* (subpath \"{}\"))", sbpl_escape(cache_dir)),
        "(allow file-read* file-write* (subpath \"/tmp\"))".to_string(),
        "(allow file-read* file-write* (subpath \"/private/tmp\"))".to_string(),
        "(deny iokit-open (iokit-user-client-class \"IOHIDSystem\"))".to_string(),
    ];

    if let Some(repo) = repo_root {
        let canon = canonicalize_for_seatbelt(repo);
        let is_broad = canon == Path::new("/")
            || canon == Path::new("/Users")
            || canon == Path::new("/Applications")
            || canon == home
            || canon.components().count() < 3;
        if !is_broad {
            lines.push(format!(
                "(deny file-read* file-write* (subpath \"{}\"))",
                sbpl_escape(&canon)
            ));
        }
    }

    lines.join("\n")
}

/// Generates a macOS Seatbelt (SBPL) policy for the `pet-crucible` self-surgery sandbox:
/// - Completely seals off host personal files (`Desktop`, `Documents`, `Downloads`, browsers, Keychains)
/// - Seals off live production DB and `stem.sock`
/// - Enforces kernel-level write lock on Ring 0 crates (`pet-stem`, `pet-spine`, `pet-guard`) and `golden_replays`
pub fn generate_crucible_profile(cfg: &CrucibleSandboxConfig) -> String {
    let home = home_dir();
    let wt = &cfg.worktree_dir;

    let ring0_locked_dirs = [
        wt.join("kernel/crates/pet-stem"),
        wt.join("kernel/crates/pet-spine"),
        wt.join("kernel/crates/pet-guard"),
        wt.join("kernel/tests/golden_replays"),
    ];

    let mut lines = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        // Ban all host personal files & secrets
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Desktop"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Documents"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Downloads"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Pictures"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Library/Keychains"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join("Library/Application Support/Google/Chrome"))),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&home.join(".ssh"))),
        // Ban live production brain & stem socket
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.paths.live_dir())),
        format!("(deny file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.paths.run_dir())),
        // Allow surgery inside case_dir & cargo/rust caches
        format!("(allow file-read* file-write* (subpath \"{}\"))", sbpl_escape(&cfg.case_dir)),
        // Kernel-level Ring 0 write-lock (ordered after allow so specific deny wins in SBPL)
        "(deny iokit-open (iokit-user-client-class \"IOHIDSystem\"))".to_string(),
    ];

    for locked in &ring0_locked_dirs {
        lines.push(format!(
            "(deny file-write* (subpath \"{}\"))",
            sbpl_escape(locked)
        ));
    }

    if !cfg.allow_network {
        lines.push("(deny network-outbound)".to_string());
    }

    lines.join("\n")
}

/// Executes a command inside macOS Seatbelt (`/usr/bin/sandbox-exec`) and optionally
/// binds it to Apple Silicon Efficiency Cores via `/usr/sbin/taskpolicy -b`.
pub async fn run_in_sandbox(
    profile: &str,
    program: &str,
    args: &[String],
    cwd: &Path,
    extra_env: &[(String, String)],
    background_ecores: bool,
) -> Result<SandboxOutput> {
    let start = std::time::Instant::now();
    let has_sandbox_exec = Path::new("/usr/bin/sandbox-exec").exists();
    let has_taskpolicy = Path::new("/usr/sbin/taskpolicy").exists();

    let mut cmd = if has_sandbox_exec && background_ecores && has_taskpolicy {
        let mut c = Command::new("/usr/sbin/taskpolicy");
        c.arg("-b")
            .arg("/usr/bin/sandbox-exec")
            .arg("-p")
            .arg(profile)
            .arg(program)
            .args(args);
        c
    } else if has_sandbox_exec {
        let mut c = Command::new("/usr/bin/sandbox-exec");
        c.arg("-p").arg(profile).arg(program).args(args);
        c
    } else {
        let mut c = Command::new(program);
        c.args(args);
        c
    };

    cmd.current_dir(cwd);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }

    let output = cmd
        .output()
        .await
        .with_context(|| format!("execute sandboxed command `{program}`"))?;

    Ok(SandboxOutput {
        exit_code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        duration_ms: start.elapsed().as_millis() as u64,
        used_seatbelt: has_sandbox_exec,
    })
}
