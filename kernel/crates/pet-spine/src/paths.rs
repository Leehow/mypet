use std::path::{Path, PathBuf};

/// Runtime directory topology rooted at `~/.pet/` (or custom test dir).
#[derive(Clone, Debug)]
pub struct PetPaths {
    pub root: PathBuf,
}

impl PetPaths {
    pub fn from_env_or_default() -> Self {
        if let Ok(custom) = std::env::var("PET_HOME") {
            if !custom.trim().is_empty() {
                return Self {
                    root: PathBuf::from(custom),
                };
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        Self {
            root: PathBuf::from(home).join(".pet"),
        }
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn live_dir(&self) -> PathBuf {
        self.root.join("live")
    }

    pub fn memory_db(&self) -> PathBuf {
        self.live_dir().join("memory.db")
    }

    pub fn config_file(&self) -> PathBuf {
        self.live_dir().join("config.toml")
    }

    pub fn remote_state_file(&self) -> PathBuf {
        self.live_dir().join("remote.json")
    }

    pub fn active_kernel_symlink(&self) -> PathBuf {
        self.live_dir().join("pet-kernel-active")
    }

    pub fn rollback_kernel_symlink(&self) -> PathBuf {
        self.live_dir().join("pet-kernel-prev")
    }

    pub fn handoff_checkpoint_file(&self) -> PathBuf {
        self.live_dir().join("last-handoff.json")
    }

    pub fn run_dir(&self) -> PathBuf {
        self.root.join("run")
    }

    pub fn stem_socket(&self) -> PathBuf {
        if let Ok(sock) = std::env::var("PET_STEM_SOCKET") {
            if !sock.trim().is_empty() {
                return PathBuf::from(sock);
            }
        }
        self.run_dir().join("stem.sock")
    }

    pub fn stem_internal_socket(&self) -> PathBuf {
        self.run_dir().join("stem-internal.sock")
    }

    pub fn workbench_dir(&self) -> PathBuf {
        self.root.join("workbench")
    }

    pub fn workbench_runs_dir(&self) -> PathBuf {
        self.workbench_dir().join("runs")
    }

    pub fn workbench_tools_dir(&self) -> PathBuf {
        self.workbench_dir().join("tools")
    }

    pub fn workbench_skills_dir(&self) -> PathBuf {
        self.workbench_dir().join("skills")
    }

    pub fn workbench_browser_profile_dir(&self) -> PathBuf {
        self.workbench_dir().join("browser-profile")
    }

    pub fn crucible_dir(&self) -> PathBuf {
        self.root.join("crucible")
    }

    pub fn crucible_cases_dir(&self) -> PathBuf {
        self.crucible_dir().join("cases")
    }

    pub fn crucible_logs_dir(&self) -> PathBuf {
        self.crucible_dir().join("logs")
    }

    pub fn ensure_layout(&self) -> std::io::Result<()> {
        for dir in [
            self.live_dir(),
            self.run_dir(),
            self.workbench_runs_dir(),
            self.workbench_tools_dir(),
            self.workbench_skills_dir(),
            self.workbench_browser_profile_dir(),
            self.crucible_cases_dir(),
            self.crucible_logs_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn is_under(path: &Path, base: &Path) -> bool {
        path.starts_with(base)
    }
}
