use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkingMemoryEntry {
    pub ts_unix: u64,
    pub source: String,
    pub text: String,
}

/// Dimension 1: In-memory working buffer with strict lane isolation between:
/// - **Dialog lane** (`user` / `assistant`): retained up to 24h and NEVER evicted by 1Hz desktop heartbeats.
/// - **Ambient lane** (`desktop` / sensors): deduplicates consecutive identical snapshots and retains the
///   configured sliding window (default 15 minutes).
#[derive(Clone, Debug)]
pub struct WorkingMemory {
    dialog_retention_secs: u64,
    ambient_retention_secs: u64,
    max_dialog_entries: usize,
    max_ambient_entries: usize,
    dialog_entries: VecDeque<WorkingMemoryEntry>,
    ambient_entries: VecDeque<WorkingMemoryEntry>,
}

impl Default for WorkingMemory {
    fn default() -> Self {
        Self::new(900, 128)
    }
}

impl WorkingMemory {
    pub fn new(retention_secs: u64, max_entries: usize) -> Self {
        let dialog_retention_secs = retention_secs.max(86_400);
        let max_dialog_entries = max_entries.clamp(64, 256);
        let max_ambient_entries = max_entries.clamp(16, 48);
        Self {
            dialog_retention_secs,
            ambient_retention_secs: retention_secs,
            max_dialog_entries,
            max_ambient_entries,
            dialog_entries: VecDeque::with_capacity(max_dialog_entries),
            ambient_entries: VecDeque::with_capacity(max_ambient_entries),
        }
    }

    pub fn push(&mut self, source: impl Into<String>, text: impl Into<String>, now_unix: u64) {
        self.push_with_ts(source, text, now_unix, now_unix);
    }

    /// Pushes an entry carrying its original `entry_ts` while pruning stale entries against `now_unix`.
    pub fn push_with_ts(
        &mut self,
        source: impl Into<String>,
        text: impl Into<String>,
        entry_ts: u64,
        now_unix: u64,
    ) {
        self.prune(now_unix);
        let source = source.into();
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        let ts_unix = entry_ts.min(now_unix.max(entry_ts));

        if is_dialog_source(&source) {
            let cutoff = now_unix.saturating_sub(self.dialog_retention_secs);
            if ts_unix < cutoff {
                return;
            }
            if let Some(last) = self.dialog_entries.back_mut() {
                if last.source == source
                    && last.text == text
                    && ts_unix.saturating_sub(last.ts_unix) <= 5
                {
                    last.ts_unix = last.ts_unix.max(ts_unix);
                    return;
                }
            }
            if self.dialog_entries.len() >= self.max_dialog_entries {
                self.dialog_entries.pop_front();
            }
            self.dialog_entries.push_back(WorkingMemoryEntry {
                ts_unix,
                source,
                text,
            });
        } else {
            let cutoff = now_unix.saturating_sub(self.ambient_retention_secs);
            if ts_unix < cutoff {
                return;
            }
            // Deduplicate consecutive identical ambient observations (e.g. 1Hz DesktopDigestChanged)
            // so unchanged desktop windows never flood the ring buffer or handoff checkpoints!
            if let Some(last) = self.ambient_entries.back_mut() {
                if last.source == source && last.text == text {
                    last.ts_unix = last.ts_unix.max(ts_unix);
                    return;
                }
            }
            if self.ambient_entries.len() >= self.max_ambient_entries {
                self.ambient_entries.pop_front();
            }
            self.ambient_entries.push_back(WorkingMemoryEntry {
                ts_unix,
                source,
                text,
            });
        }
    }

    pub fn prune(&mut self, now_unix: u64) {
        let dialog_cutoff = now_unix.saturating_sub(self.dialog_retention_secs);
        while let Some(front) = self.dialog_entries.front() {
            if front.ts_unix < dialog_cutoff {
                self.dialog_entries.pop_front();
            } else {
                break;
            }
        }
        let ambient_cutoff = now_unix.saturating_sub(self.ambient_retention_secs);
        while let Some(front) = self.ambient_entries.front() {
            if front.ts_unix < ambient_cutoff {
                self.ambient_entries.pop_front();
            } else {
                break;
            }
        }
    }

    /// Returns the most recent `user` / `assistant` turns in chronological order (oldest -> newest).
    pub fn recent_dialog(&self, limit: usize) -> Vec<WorkingMemoryEntry> {
        let len = self.dialog_entries.len();
        let start = len.saturating_sub(limit);
        self.dialog_entries.iter().skip(start).cloned().collect()
    }

    /// Returns the most recent distinct `desktop` glances in reverse-chronological order (newest -> oldest).
    pub fn recent_desktop(&self, limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        for e in self.ambient_entries.iter().rev() {
            if e.source == "desktop" {
                if out.last().map(String::as_str) != Some(e.text.as_str()) {
                    out.push(e.text.clone());
                }
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }

    /// Returns the most recent merged entries across dialog & ambient lanes in chronological order.
    pub fn recent(&self, limit: usize) -> Vec<WorkingMemoryEntry> {
        let mut merged = self.merged_chronological();
        let len = merged.len();
        if len > limit {
            merged.drain(0..(len - limit));
        }
        merged
    }

    pub fn export_lines(&self) -> Vec<String> {
        self.merged_chronological()
            .into_iter()
            .map(|e| format!("[{}] {}: {}", e.ts_unix, e.source, e.text))
            .collect()
    }

    /// Restores exported `[ts_unix] source: text` lines while preserving original `source` (`user`,
    /// `assistant`, `desktop`) and timestamp instead of flattening everything into `"handoff"`.
    pub fn import_lines(&mut self, lines: &[String], now_unix: u64) {
        for line in lines {
            if let Some((ts_unix, source, text)) = parse_exported_line(line) {
                self.push_with_ts(source, text, ts_unix, now_unix);
            } else {
                self.push_with_ts("handoff", line.clone(), now_unix, now_unix);
            }
        }
    }

    fn merged_chronological(&self) -> Vec<WorkingMemoryEntry> {
        let mut merged: Vec<WorkingMemoryEntry> =
            Vec::with_capacity(self.dialog_entries.len() + self.ambient_entries.len());
        merged.extend(self.dialog_entries.iter().cloned());
        merged.extend(self.ambient_entries.iter().cloned());
        merged.sort_by_key(|e| e.ts_unix);
        merged
    }
}

fn is_dialog_source(source: &str) -> bool {
    matches!(source, "user" | "assistant")
}

fn parse_exported_line(line: &str) -> Option<(u64, String, String)> {
    let rest = line.strip_prefix('[')?;
    let close_idx = rest.find("] ")?;
    let ts_str = &rest[..close_idx];
    let ts_unix = ts_str.parse::<u64>().ok()?;
    let body = &rest[(close_idx + 2)..];
    let sep_idx = body.find(": ")?;
    let source = &body[..sep_idx];
    if source.is_empty()
        || source.len() > 32
        || !source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    let text = &body[(sep_idx + 2)..];
    Some((ts_unix, source.to_string(), text.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_heartbeat_flood_never_evicts_dialog_and_deduplicates() {
        let mut wm = WorkingMemory::default();
        let t0 = 1_700_000_000;
        wm.push("assistant", "主人最近有没有什么纯粹图个开心的小爱好呀？", t0);
        wm.push("user", "我把你造出来算不算？", t0 + 10);

        // Simulate 300 seconds (5 minutes) of 1Hz identical desktop heartbeats
        for dt in 1..=300 {
            wm.push("desktop", "[Antigravity] Digital Life | code", t0 + 10 + dt);
        }

        let dialog = wm.recent_dialog(10);
        assert_eq!(dialog.len(), 2);
        assert_eq!(dialog[0].source, "assistant");
        assert!(dialog[0].text.contains("小爱好"));
        assert_eq!(dialog[1].source, "user");
        assert_eq!(dialog[1].text, "我把你造出来算不算？");

        // Identical desktop snapshots collapsed into 1 entry instead of 300!
        let desktop = wm.recent_desktop(10);
        assert_eq!(desktop.len(), 1);
        assert_eq!(wm.export_lines().len(), 3);
    }

    #[test]
    fn export_and_import_lines_preserves_exact_source_and_multiline_text() {
        let mut wm = WorkingMemory::default();
        let t0 = 1_700_000_000;
        wm.push("assistant", "第一行\n第二行：小爱好呀？", t0);
        wm.push("user", "我把你造出来算不算？", t0 + 45);
        wm.push("desktop", "[Terminal] cargo test | ok", t0 + 50);

        let exported = wm.export_lines();
        assert_eq!(exported.len(), 3);

        let mut restored = WorkingMemory::default();
        restored.import_lines(&exported, t0 + 120);

        let dialog = restored.recent_dialog(10);
        assert_eq!(dialog.len(), 2);
        assert_eq!(dialog[0].source, "assistant");
        assert_eq!(dialog[0].ts_unix, t0);
        assert!(dialog[0].text.contains("第一行\n第二行"));
        assert_eq!(dialog[1].source, "user");
        assert_eq!(dialog[1].ts_unix, t0 + 45);
        assert_eq!(restored.recent_desktop(4), vec!["[Terminal] cargo test | ok"]);
    }
}
