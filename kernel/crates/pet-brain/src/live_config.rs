//! A runtime TOML config file under `<PET_HOME>/live/` that the user can edit while the pet runs.
//!
//! The file is written from an embedded default on first use and re-read whenever its modification
//! time changes. A file that fails to parse is ignored with a warning and the last good value (or the
//! embedded default) stays in effect, so a typo never takes a feature down.

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

pub struct LiveTomlFile<T> {
    path: PathBuf,
    default_text: &'static str,
    parse: fn(&str) -> Result<T>,
    mtime: Option<SystemTime>,
    value: Arc<T>,
}

impl<T> LiveTomlFile<T> {
    /// `parse` must accept `default_text`; the embedded default is the starting value.
    pub fn new(path: PathBuf, default_text: &'static str, parse: fn(&str) -> Result<T>) -> Self {
        let value = Arc::new(parse(default_text).expect("embedded default config must parse"));
        Self { path, default_text, parse, mtime: None, value }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Writes the default file if missing, then reloads if the file changed since the last look.
    pub fn refresh(&mut self) -> Arc<T> {
        if !self.path.exists() {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&self.path, self.default_text) {
                Ok(()) => tracing::info!(path = %self.path.display(), "wrote default config"),
                Err(e) => tracing::warn!(path = %self.path.display(), error = %e, "cannot write default config"),
            }
        }
        let mtime = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if mtime.is_some() && mtime != self.mtime {
            self.mtime = mtime;
            let loaded = std::fs::read_to_string(&self.path)
                .with_context(|| format!("read {}", self.path.display()))
                .and_then(|text| (self.parse)(&text));
            match loaded {
                Ok(v) => {
                    tracing::info!(path = %self.path.display(), "loaded config");
                    self.value = Arc::new(v);
                }
                Err(e) => tracing::warn!(
                    path = %self.path.display(),
                    error = format!("{e:#}"),
                    "config not reloaded; keeping the previous one"
                ),
            }
        }
        self.value.clone()
    }

    #[cfg(test)]
    pub(crate) fn forget_mtime(&mut self) {
        self.mtime = None;
    }
}
