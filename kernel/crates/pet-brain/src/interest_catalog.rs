//! The pet's curiosity catalog (interest families, excursion starting pages, search engines), loaded from
//! an editable TOML file instead of being compiled in.
//!
//! The runtime copy lives at `<PET_HOME>/live/interest_sources.toml`. It is created from the embedded
//! default on first use, and re-read whenever its modification time changes, so edits take effect on the
//! pet's next excursion without a rebuild or restart. A file that fails to parse is ignored with a warning
//! and the last good catalog (or the embedded default) stays in use.

use anyhow::{bail, Context, Result};
use pet_spine::PetPaths;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// The default catalog shipped with the app; written out as the runtime file when none exists.
pub const DEFAULT_CATALOG_TOML: &str = include_str!("../assets/interest_sources.toml");

pub const CATALOG_FILE_NAME: &str = "interest_sources.toml";

/// A broad family of things DaFeiYu can be curious about. `keywords` recognise the family inside free-text
/// interests/goals (zh + en) for novelty tracking and habituation.
#[derive(Clone, Debug, Deserialize)]
pub struct InterestFamily {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub keywords: Vec<String>,
}

/// One concrete starting page for an idle excursion.
#[derive(Clone, Debug, Deserialize)]
pub struct InterestSeed {
    pub family: String,
    pub topic: String,
    pub url: String,
}

/// A search engine the pet can type her own evolved interests into; the query is appended to `url_prefix`.
#[derive(Clone, Debug, Deserialize)]
pub struct SearchEngine {
    pub name: String,
    pub url_prefix: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct InterestCatalog {
    #[serde(default)]
    pub families: Vec<InterestFamily>,
    #[serde(default)]
    pub seeds: Vec<InterestSeed>,
    #[serde(default)]
    pub search_engines: Vec<SearchEngine>,
}

impl InterestCatalog {
    /// Parses and sanity-checks a catalog. Rejects catalogs with no seeds, so a half-emptied file can't
    /// leave the pet with nowhere to go.
    pub fn parse(text: &str) -> Result<Self> {
        let catalog: InterestCatalog = toml::from_str(text).context("invalid interest catalog TOML")?;
        if catalog.seeds.is_empty() {
            bail!("interest catalog has no [[seeds]]");
        }
        if let Some(s) = catalog.seeds.iter().find(|s| s.url.trim().is_empty() || s.topic.trim().is_empty()) {
            bail!("interest seed has an empty url or topic: {s:?}");
        }
        if let Some(e) = catalog.search_engines.iter().find(|e| e.url_prefix.trim().is_empty()) {
            bail!("search engine {:?} has an empty url_prefix", e.name);
        }
        Ok(catalog)
    }

    pub fn embedded_default() -> Arc<Self> {
        static DEFAULT: OnceLock<Arc<InterestCatalog>> = OnceLock::new();
        DEFAULT
            .get_or_init(|| Arc::new(Self::parse(DEFAULT_CATALOG_TOML).expect("embedded interest catalog must parse")))
            .clone()
    }

    pub fn family_keywords(&self, id: &str) -> Vec<String> {
        self.families
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.keywords.clone())
            .unwrap_or_default()
    }
}

/// Watches one catalog file, reloading it when its mtime changes and keeping the last good version on error.
struct CatalogFile {
    path: PathBuf,
    mtime: Option<SystemTime>,
    catalog: Arc<InterestCatalog>,
}

impl CatalogFile {
    fn new(path: PathBuf) -> Self {
        Self { path, mtime: None, catalog: InterestCatalog::embedded_default() }
    }

    /// Writes the default file if missing, then reloads if the file changed since the last look.
    fn refresh(&mut self) -> Arc<InterestCatalog> {
        if !self.path.exists() {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&self.path, DEFAULT_CATALOG_TOML) {
                Ok(()) => tracing::info!(path = %self.path.display(), "wrote default interest catalog"),
                Err(e) => tracing::warn!(path = %self.path.display(), error = %e, "cannot write interest catalog"),
            }
        }
        let mtime = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if mtime.is_some() && mtime != self.mtime {
            self.mtime = mtime;
            match load_catalog_file(&self.path) {
                Ok(c) => {
                    tracing::info!(
                        path = %self.path.display(),
                        seeds = c.seeds.len(),
                        engines = c.search_engines.len(),
                        "loaded interest catalog"
                    );
                    self.catalog = Arc::new(c);
                }
                Err(e) => tracing::warn!(
                    path = %self.path.display(),
                    error = format!("{e:#}"),
                    "interest catalog not reloaded; keeping the previous one"
                ),
            }
        }
        self.catalog.clone()
    }
}

fn load_catalog_file(path: &Path) -> Result<InterestCatalog> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    InterestCatalog::parse(&text)
}

static ACTIVE: Mutex<Option<CatalogFile>> = Mutex::new(None);

/// Points the catalog at `<paths>/live/interest_sources.toml` and loads it (writing the default if missing).
/// Call once at startup; without it the first `current()` uses `PetPaths::from_env_or_default()`.
pub fn init(paths: &PetPaths) -> PathBuf {
    let path = paths.live_dir().join(CATALOG_FILE_NAME);
    let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = CatalogFile::new(path.clone());
    file.refresh();
    *guard = Some(file);
    path
}

/// The catalog currently in effect (re-read from disk if the file was edited).
#[cfg(not(test))]
pub fn current() -> Arc<InterestCatalog> {
    let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(|| {
            CatalogFile::new(PetPaths::from_env_or_default().live_dir().join(CATALOG_FILE_NAME))
        })
        .refresh()
}

/// Unit tests never touch the user's real pet directory.
#[cfg(test)]
pub fn current() -> Arc<InterestCatalog> {
    InterestCatalog::embedded_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_default_parses_and_is_consistent() {
        let c = InterestCatalog::embedded_default();
        assert!(c.families.len() >= 12);
        assert!(c.seeds.len() >= 40);
        assert!(c.search_engines.len() >= 3);
        for s in &c.seeds {
            assert!(c.families.iter().any(|f| f.id == s.family), "unknown family {}", s.family);
        }
    }

    #[test]
    fn writes_default_then_hot_reloads_and_survives_bad_edits() {
        let dir = std::env::temp_dir().join(format!("pet-catalog-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join(CATALOG_FILE_NAME);
        let mut file = CatalogFile::new(path.clone());

        let first = file.refresh();
        assert!(path.exists(), "default file should be written");
        assert_eq!(first.seeds.len(), InterestCatalog::embedded_default().seeds.len());

        let edited = "[[families]]\nid = \"x\"\nlabel = \"X\"\n\n[[seeds]]\nfamily = \"x\"\ntopic = \"只有一个\"\nurl = \"https://example.org/\"\n";
        std::fs::write(&path, edited).unwrap();
        file.mtime = None; // mtime granularity may hide a same-second edit
        let reloaded = file.refresh();
        assert_eq!(reloaded.seeds.len(), 1);
        assert_eq!(reloaded.seeds[0].topic, "只有一个");

        std::fs::write(&path, "[[seeds]\nthis is not toml").unwrap();
        file.mtime = None;
        let kept = file.refresh();
        assert_eq!(kept.seeds.len(), 1, "a malformed file must keep the last good catalog");

        std::fs::write(&path, "[[families]]\nid = \"x\"\nlabel = \"X\"\n").unwrap();
        file.mtime = None;
        assert_eq!(file.refresh().seeds.len(), 1, "a catalog without seeds is rejected");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
