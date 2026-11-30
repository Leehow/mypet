use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkingMemoryEntry {
    pub ts_unix: u64,
    pub source: String,
    pub text: String,
}

/// Dimension 1: In-memory ring buffer retaining the last 15 minutes of desktop stream & dialogue.
#[derive(Clone, Debug)]
pub struct WorkingMemory {
    retention_secs: u64,
    max_entries: usize,
    entries: VecDeque<WorkingMemoryEntry>,
}

impl Default for WorkingMemory {
    fn default() -> Self {
        Self::new(900, 128)
    }
}

impl WorkingMemory {
    pub fn new(retention_secs: u64, max_entries: usize) -> Self {
        Self {
            retention_secs,
            max_entries,
            entries: VecDeque::with_capacity(max_entries),
        }
    }

    pub fn push(&mut self, source: impl Into<String>, text: impl Into<String>, now_unix: u64) {
        self.prune(now_unix);
        if self.entries.len() >= self.max_entries {
            self.entries.pop_front();
        }
        self.entries.push_back(WorkingMemoryEntry {
            ts_unix: now_unix,
            source: source.into(),
            text: text.into(),
        });
    }

    pub fn prune(&mut self, now_unix: u64) {
        let cutoff = now_unix.saturating_sub(self.retention_secs);
        while let Some(front) = self.entries.front() {
            if front.ts_unix < cutoff {
                self.entries.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn recent(&self, limit: usize) -> Vec<WorkingMemoryEntry> {
        let len = self.entries.len();
        let start = len.saturating_sub(limit);
        self.entries.iter().skip(start).cloned().collect()
    }

    pub fn export_lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|e| format!("[{}] {}: {}", e.ts_unix, e.source, e.text))
            .collect()
    }

    pub fn import_lines(&mut self, lines: &[String], now_unix: u64) {
        for line in lines {
            self.push("handoff", line.clone(), now_unix);
        }
    }
}
