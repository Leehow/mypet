//! Four-Layer Perception -> Human-Like Attention Gate -> Persistent Situation Cognition
//! + Agency-Driven Music & Video Co-Presence + Privacy Pause Hygiene.
//!
//! Layers:
//! - L1/L2 inputs arrive via `DesktopDigestChanged`, `AudioListening`, and `VideoFrameDigest`.
//! - `ScreenGlance`: the shell's periodic, change-gated screenshot of the whole display; every few minutes
//!   one is shown to a vision model so her situation cognition is grounded in what is actually on screen.
//! - L3 (`DesktopTrajectoryEntry` with micro-interruption hysteresis >= 8s) links recent minutes
//!   of apps, files, browser topics, and compiler/runtime errors into a coherent behavioral chain.
//! - Attention Gate (`AttentionGate`) scores local zero-token salience and enforces a strict hourly
//!   LLM update budget + cooldown so 95%+ of routine activity costs zero tokens.
//! - L4 (`HostSituationModel`) maintains evolving structured cognition:
//!   `current_activity`, `inferred_goal`, `completed_steps`, `active_blockers`, `evidence`,
//!   `confidence` (with time decay), `flow_depth`, and `interruptibility`.
//! - Media Co-Presence (`MediaCompanionEngine`) ensures DaFeiYu NEVER blindly dances/watches on
//!   every system sound — she joins Music/Video ONLY via (a) explicit host invitation or
//!   (b) autonomous biological/personality/taste decision with bounded sessions and cooldowns.

use pet_spine::{KernelMessage, ModulatorSnapshot};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// Authoritative co-presence mode owned by DaFeiYu's brain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaCompanionMode {
    Off,
    Music,
    Video,
}

impl MediaCompanionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Music => "music",
            Self::Video => "video",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "music" | "listen" | "song" => Self::Music,
            "video" | "watch" | "movie" => Self::Video,
            _ => Self::Off,
        }
    }
}

/// Conversational intent parsed from host chat messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCompanionIntent {
    JoinMusic,
    JoinVideo,
    Leave,
}

/// Latest passive audio/media telemetry from macOS `SystemAudioListener`.
#[derive(Clone, Debug, Default)]
pub struct PassiveMediaSignal {
    pub playing: bool,
    pub source_app: String,
    pub track_title: String,
    pub bpm: f32,
    pub energy: f32,
    pub bass_energy: f32,
    pub mid_energy: f32,
    pub treble_energy: f32,
    pub vibe_label: String,
    pub is_video_context: bool,
    pub started_playing_unix: u64,
    pub updated_unix: u64,
    pub last_stopped_unix: u64,
}

/// Summary of a finished music/video co-presence session for episodic memory & REM dream taste evolution.
#[derive(Clone, Debug)]
pub struct CompletedMediaSession {
    pub mode: MediaCompanionMode,
    pub invited_by_host: bool,
    pub title: String,
    pub source_app: String,
    pub duration_secs: u64,
    pub highlights: Vec<String>,
    pub vibe_label: String,
}

/// One finished video (switched away from, or session ended) waiting to be digested into memory.
#[derive(Clone, Debug)]
pub struct VideoDigestInput {
    pub title: String,
    pub source_app: String,
    pub duration_secs: u64,
    pub transcript: Vec<String>,
    pub comments: Vec<String>,
}

/// Decision returned when DaFeiYu autonomously joins or naturally exits a media session.
#[derive(Clone, Debug)]
pub struct MediaTransitionOutcome {
    pub changed: bool,
    pub status_msg: KernelMessage,
    pub mode: MediaCompanionMode,
    pub invited_by_host: bool,
    pub announcement: Option<(String, String)>, // (bubble_text, mood)
    pub completed_session: Option<CompletedMediaSession>,
}

/// Rolling L3 behavioral trajectory span (deduplicated & hysteresis-filtered).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesktopTrajectoryEntry {
    pub app: String,
    pub bundle_id: String,
    pub title: String,
    pub content_hint: String,
    pub file_hint: Option<String>,
    pub detected_errors: Vec<String>,
    pub started_unix: u64,
    pub last_seen_unix: u64,
    pub dwell_secs: u64,
}

#[derive(Clone, Debug)]
struct PendingWindowCandidate {
    app: String,
    title: String,
    content_hint: String,
    file_hint: Option<String>,
    detected_errors: Vec<String>,
    first_seen_unix: u64,
    last_seen_unix: u64,
}

/// L4 Persistent Cognitive State: what DaFeiYu currently understands about what the host is doing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostSituationModel {
    pub current_activity: String,
    pub inferred_goal: String,
    #[serde(default)]
    pub completed_steps: Vec<String>,
    #[serde(default)]
    pub active_blockers: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    /// 0.0..=1.0 confidence (decays over quiet periods; governs how assertively DaFeiYu speaks about it)
    pub confidence: f32,
    /// 0.0..=1.0 host deep-focus flow depth
    pub flow_depth: f32,
    /// 0.0..=1.0 how welcome a gentle remark would be right now (inverse of flow protection)
    pub interruptibility: f32,
    pub updated_unix: u64,
    #[serde(default)]
    pub last_evidence_unix: u64,
    /// What she actually saw the last time she looked at a screenshot (empty when no vision model saw it).
    #[serde(default)]
    pub screen_observation: String,
    #[serde(default)]
    pub screen_observed_unix: u64,
    /// Running log of distinct activities she noticed today: (start_unix, activity), oldest first.
    #[serde(default)]
    pub activity_log: Vec<(u64, String)>,
    /// The host's parallel lines of work/play, most recently active first (see `workstreams`).
    #[serde(default)]
    pub workstreams: Vec<crate::workstreams::Workstream>,
    /// Which of `workstreams` the current activity belongs to.
    #[serde(default)]
    pub active_workstream_id: String,
}

impl Default for HostSituationModel {
    fn default() -> Self {
        Self {
            current_activity: "刚建立桌面观察，暂未形成明确判断".to_string(),
            inferred_goal: String::new(),
            completed_steps: Vec::new(),
            active_blockers: Vec::new(),
            evidence: Vec::new(),
            confidence: 0.0,
            flow_depth: 0.25,
            interruptibility: 0.55,
            updated_unix: 0,
            last_evidence_unix: 0,
            screen_observation: String::new(),
            screen_observed_unix: 0,
            activity_log: Vec::new(),
            workstreams: Vec::new(),
            active_workstream_id: String::new(),
        }
    }
}

/// One periodic screenshot from the shell's `ScreenGlanceManager`.
#[derive(Clone, Debug)]
pub struct ScreenGlance {
    pub ts_unix: u64,
    pub path: String,
    pub app: String,
    pub title: String,
    pub change_score: f32,
}

/// How often she actually *looks* (vision LLM) at the rolling screenshots.
const GLANCE_LOOK_MIN_SECS: u64 = 300;
const GLANCE_LOOK_BIG_CHANGE_SECS: u64 = 150;
const GLANCE_LOOK_STALE_SECS: u64 = 1200;
const GLANCE_LOOKS_PER_HOUR: usize = 8;
/// A glance older than this is no longer "what's on screen now".
pub const GLANCE_FRESH_SECS: u64 = 240;
const ACTIVITY_LOG_MAX: usize = 16;

/// Structured delta returned by Tier-1 lightweight situation inference LLM.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SituationInferenceJson {
    #[serde(default)]
    pub current_activity: String,
    #[serde(default)]
    pub inferred_goal: String,
    #[serde(default)]
    pub completed_steps: Vec<String>,
    #[serde(default)]
    pub active_blockers: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub confidence: f32,
    /// Only filled when a screenshot was attached and actually seen.
    #[serde(default)]
    pub screen_observation: String,
    /// Which of the host's lines of work/play the current activity belongs to.
    #[serde(default)]
    pub workstream: Option<crate::workstreams::WorkstreamUpdate>,
}

/// Request payload emitted by the Attention Gate when salience + budget allow a Tier-1 LLM update.
#[derive(Clone, Debug)]
pub struct AttentionTriggerPayload {
    pub reason: String,
    pub salience: f32,
    pub timeline_text: String,
    pub previous_situation: HostSituationModel,
    /// Screenshots to look at (empty = text-only trajectory inference).
    pub image_paths: Vec<String>,
}

/// Human-like selective attention & token budget gatekeeper.
#[derive(Clone, Debug)]
pub struct AttentionGate {
    hourly_llm_timestamps: VecDeque<u64>,
    pub max_updates_per_hour: u32,
    pub min_interval_secs: u64,
    pub blocker_interval_secs: u64,
    pub salience_threshold: f32,
    last_llm_update_unix: u64,
    last_assessed_signature: String,
    last_tokens: HashSet<String>,
    repeated_blocker_first_unix: Option<u64>,
    repeated_blocker_sig: String,
    in_flight: bool,
}

impl Default for AttentionGate {
    fn default() -> Self {
        Self {
            hourly_llm_timestamps: VecDeque::with_capacity(16),
            max_updates_per_hour: 8,
            min_interval_secs: 180,
            blocker_interval_secs: 90,
            salience_threshold: 0.55,
            last_llm_update_unix: 0,
            last_assessed_signature: String::new(),
            last_tokens: HashSet::new(),
            repeated_blocker_first_unix: None,
            repeated_blocker_sig: String::new(),
            in_flight: false,
        }
    }
}

impl AttentionGate {
    pub fn prune_hour(&mut self, now_unix: u64) {
        let cutoff = now_unix.saturating_sub(3600);
        while let Some(&front) = self.hourly_llm_timestamps.front() {
            if front < cutoff {
                self.hourly_llm_timestamps.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn used_in_last_hour(&mut self, now_unix: u64) -> u32 {
        self.prune_hour(now_unix);
        self.hourly_llm_timestamps.len() as u32
    }

    pub fn record_llm_dispatch(&mut self, now_unix: u64) {
        self.prune_hour(now_unix);
        self.hourly_llm_timestamps.push_back(now_unix);
        self.last_llm_update_unix = now_unix;
        self.in_flight = true;
    }

    pub fn mark_llm_finished(&mut self) {
        self.in_flight = false;
    }
}

/// Unified Cognitive Perception, Attention Gate, Situation State, Privacy Gate & Media Agency Engine.
pub struct SituationAndMediaEngine {
    pub situation: HostSituationModel,
    pub attention: AttentionGate,
    pub trajectory: VecDeque<DesktopTrajectoryEntry>,
    pending_window: Option<PendingWindowCandidate>,
    recent_switch_timestamps: VecDeque<u64>,
    pub privacy_paused_until_unix: Option<u64>,

    // Media Co-Presence state
    pub media_mode: MediaCompanionMode,
    pub invited_by_host: bool,
    pub media_started_unix: u64,
    pub media_expires_at_unix: Option<u64>,
    pub media_cooldown_until_unix: u64,
    pub media_decline_until_unix: u64,
    pub media_decline_sig: String,
    pub media_target_app: Option<String>,
    pub media_title: Option<String>,
    pub media_reason: String,
    pub passive_media: PassiveMediaSignal,
    pub recent_keyframes: VecDeque<(u64, String)>,
    pub recent_transcript: VecDeque<(u64, String)>,
    /// Title of the window the latest keyframe came from (to notice video switches).
    pub watched_title: Option<String>,
    /// Her own remarks while watching the current video (what she found interesting).
    pub watch_comments: Vec<String>,
    pub video_segment_started_unix: u64,
    pub pending_video_digests: Vec<VideoDigestInput>,
    pub session_highlights: Vec<String>,
    pub last_watch_commentary_unix: u64,
    pub watch_frames_dir: PathBuf,
    /// Rolling periodic screenshots (newest last); files are owned and rotated by the shell.
    pub recent_glances: VecDeque<ScreenGlance>,
    glance_looks: VecDeque<u64>,
    last_glance_look_unix: u64,
}

impl SituationAndMediaEngine {
    pub fn new(watch_frames_dir: PathBuf) -> Self {
        Self {
            situation: HostSituationModel::default(),
            attention: AttentionGate::default(),
            trajectory: VecDeque::with_capacity(28),
            pending_window: None,
            recent_switch_timestamps: VecDeque::with_capacity(16),
            privacy_paused_until_unix: None,
            media_mode: MediaCompanionMode::Off,
            invited_by_host: false,
            media_started_unix: 0,
            media_expires_at_unix: None,
            media_cooldown_until_unix: 0,
            media_decline_until_unix: 0,
            media_decline_sig: String::new(),
            media_target_app: None,
            media_title: None,
            media_reason: "安静待机中".to_string(),
            passive_media: PassiveMediaSignal::default(),
            recent_keyframes: VecDeque::with_capacity(4),
            recent_transcript: VecDeque::with_capacity(14),
            watched_title: None,
            watch_comments: Vec::new(),
            video_segment_started_unix: 0,
            pending_video_digests: Vec::new(),
            session_highlights: Vec::new(),
            last_watch_commentary_unix: 0,
            watch_frames_dir,
            recent_glances: VecDeque::with_capacity(6),
            glance_looks: VecDeque::with_capacity(GLANCE_LOOKS_PER_HOUR + 1),
            last_glance_look_unix: 0,
        }
    }

    pub fn is_privacy_paused(&mut self, now_unix: u64) -> bool {
        match self.privacy_paused_until_unix {
            None => false,
            Some(until) if until == u64::MAX => true,
            Some(until) if now_unix < until => true,
            Some(_) => {
                self.privacy_paused_until_unix = None;
                false
            }
        }
    }

    /// Engages or releases upstream privacy pause ("闭眼捂耳"), optionally wiping all rolling frames & trajectory.
    pub fn set_privacy_pause(
        &mut self,
        paused: bool,
        duration_secs: Option<u64>,
        clear_cache: bool,
        now_unix: u64,
    ) -> Option<MediaTransitionOutcome> {
        if paused {
            self.privacy_paused_until_unix = match duration_secs {
                Some(d) if d > 0 => Some(now_unix.saturating_add(d)),
                _ => Some(u64::MAX),
            };
        } else {
            self.privacy_paused_until_unix = None;
        }

        let mut media_outcome = None;
        if paused || clear_cache {
            if self.media_mode != MediaCompanionMode::Off {
                media_outcome = Some(self.set_media_mode_internal(
                    MediaCompanionMode::Off,
                    false,
                    None,
                    None,
                    "已开启隐私暂停，乖乖闭眼捂耳~".to_string(),
                    None,
                    now_unix,
                    false,
                ));
            }
            self.wipe_watch_frames();
            self.recent_transcript.clear();
            self.watched_title = None;
            self.forget_screen_glances();
            if clear_cache {
                self.trajectory.clear();
                self.pending_window = None;
                self.situation = HostSituationModel::default();
            }
        }
        media_outcome
    }

    /// Physically deletes rolling temporary keyframe PNGs in `~/.pet/live/watch-frames/`.
    pub fn wipe_watch_frames(&mut self) {
        for (_, p) in self.recent_keyframes.drain(..) {
            let _ = std::fs::remove_file(&p);
        }
        if let Ok(entries) = std::fs::read_dir(&self.watch_frames_dir) {
            for ent in entries.flatten() {
                let path = ent.path();
                if path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("jpg"))
                    .unwrap_or(false)
                {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }

    pub fn media_status_message(&self) -> KernelMessage {
        KernelMessage::MediaCompanionStatus {
            mode: self.media_mode.as_str().to_string(),
            invited_by_host: self.invited_by_host,
            target_app: self.media_target_app.clone(),
            title: self.media_title.clone(),
            reason: self.media_reason.clone(),
            expires_at_unix: self.media_expires_at_unix,
        }
    }

    pub fn situation_status_message(&mut self, now_unix: u64) -> KernelMessage {
        let used = self.attention.used_in_last_hour(now_unix);
        let paused_until = if self.is_privacy_paused(now_unix) {
            self.privacy_paused_until_unix
        } else {
            None
        };
        KernelMessage::SituationStatus {
            current_activity: self.situation.current_activity.clone(),
            inferred_goal: self.situation.inferred_goal.clone(),
            completed_steps: self.situation.completed_steps.clone(),
            active_blockers: self.situation.active_blockers.clone(),
            confidence: self.decayed_confidence(now_unix),
            flow_depth: self.situation.flow_depth,
            interruptibility: self.situation.interruptibility,
            attention_budget_used_hour: used,
            attention_budget_limit_hour: self.attention.max_updates_per_hour,
            privacy_paused_until: paused_until,
            updated_unix: self.situation.updated_unix,
            workstreams: self
                .situation
                .workstreams
                .iter()
                .map(|w| pet_spine::WorkstreamBrief {
                    title: w.title.clone(),
                    kind: w.kind.clone(),
                    goal: w.goal.clone(),
                    status: w.status.clone(),
                    blockers: w.blockers.clone(),
                    last_active_unix: w.last_active_unix,
                    active: w.id == self.situation.active_workstream_id,
                })
                .collect(),
        }
    }

    /// Confidence smoothly decays when no corroborating evidence has arrived recently.
    pub fn decayed_confidence(&self, now_unix: u64) -> f32 {
        if self.situation.confidence <= 0.01 {
            return 0.0;
        }
        let ref_ts = self
            .situation
            .last_evidence_unix
            .max(self.situation.updated_unix);
        if ref_ts == 0 || now_unix <= ref_ts {
            return self.situation.confidence.clamp(0.0, 1.0);
        }
        let quiet_mins = (now_unix - ref_ts) as f32 / 60.0;
        let decay = (quiet_mins / 10.0) * 0.08;
        (self.situation.confidence - decay).clamp(0.0, 1.0)
    }

    /// Ingests an L1/L2 `DesktopDigestChanged` event through:
    /// 1) Privacy hard-gate,
    /// 2) Micro-interruption hysteresis (>= 8s dwell before counting as task switch),
    /// 3) Local semantic error/file extraction & flow-depth computation,
    /// 4) Tier-0 Salience Gate -> optionally returns `AttentionTriggerPayload` for Tier-1 LLM update.
    #[allow(clippy::too_many_arguments)]
    pub fn ingest_desktop_digest(
        &mut self,
        app: &str,
        bundle_id: &str,
        title: &str,
        ocr_diff: &str,
        idle_secs: u64,
        privacy_redacted: bool,
        is_asleep: bool,
        now_unix: u64,
    ) -> Option<AttentionTriggerPayload> {
        if self.is_privacy_paused(now_unix) || privacy_redacted {
            return None;
        }

        // Update flow_depth & interruptibility immediately on every heartbeat
        self.update_flow_metrics(idle_secs, now_unix);

        let app_clean = app.trim().to_string();
        let title_clean = title.trim().to_string();
        if app_clean.is_empty() {
            return None;
        }

        let detected_errors = extract_error_signals(ocr_diff);
        let file_hint = extract_file_or_domain_hint(&app_clean, &title_clean, ocr_diff);
        let content_hint = compact_content_hint(ocr_diff);

        // Check whether this matches the current latest L3 trajectory span
        let same_as_current = self.trajectory.back().map(|last| {
            last.app.eq_ignore_ascii_case(&app_clean)
                && titles_closely_match(&last.title, &title_clean)
        });

        let mut task_switched = false;
        let mut new_error_appeared = false;

        if same_as_current == Some(true) {
            self.pending_window = None;
            if let Some(last) = self.trajectory.back_mut() {
                last.last_seen_unix = now_unix;
                last.dwell_secs = now_unix.saturating_sub(last.started_unix);
                if !content_hint.is_empty() {
                    last.content_hint = content_hint.clone();
                }
                if file_hint.is_some() {
                    last.file_hint = file_hint.clone();
                }
                for err in &detected_errors {
                    if !last.detected_errors.contains(err) {
                        new_error_appeared = true;
                        last.detected_errors.push(err.clone());
                        if last.detected_errors.len() > 4 {
                            last.detected_errors.remove(0);
                        }
                    }
                }
            }
            self.situation.last_evidence_unix = now_unix;
        } else {
            // Micro-interruption hysteresis: require >= 8s sustained focus (or immediate concrete error)
            // before promoting a window change into the L3 behavioral chain!
            let promote = match &mut self.pending_window {
                Some(cand)
                    if cand.app.eq_ignore_ascii_case(&app_clean)
                        && titles_closely_match(&cand.title, &title_clean) =>
                {
                    cand.last_seen_unix = now_unix;
                    if !content_hint.is_empty() {
                        cand.content_hint = content_hint.clone();
                    }
                    if file_hint.is_some() {
                        cand.file_hint = file_hint.clone();
                    }
                    if !detected_errors.is_empty() {
                        cand.detected_errors = detected_errors.clone();
                    }
                    now_unix.saturating_sub(cand.first_seen_unix) >= 8
                        || !cand.detected_errors.is_empty()
                }
                _ => {
                    let immediate_first = self.trajectory.is_empty() || !detected_errors.is_empty();
                    if !immediate_first {
                        self.pending_window = Some(PendingWindowCandidate {
                            app: app_clean.clone(),
                            title: title_clean.clone(),
                            content_hint: content_hint.clone(),
                            file_hint: file_hint.clone(),
                            detected_errors: detected_errors.clone(),
                            first_seen_unix: now_unix,
                            last_seen_unix: now_unix,
                        });
                    }
                    immediate_first
                }
            };

            if promote {
                let first_seen = self
                    .pending_window
                    .take()
                    .map(|p| p.first_seen_unix)
                    .unwrap_or(now_unix);
                let prev_app_diff = self
                    .trajectory
                    .back()
                    .map(|last| !last.app.eq_ignore_ascii_case(&app_clean))
                    .unwrap_or(true);
                if prev_app_diff {
                    self.recent_switch_timestamps.push_back(now_unix);
                    while let Some(&front) = self.recent_switch_timestamps.front() {
                        if now_unix.saturating_sub(front) > 180 {
                            self.recent_switch_timestamps.pop_front();
                        } else {
                            break;
                        }
                    }
                }
                task_switched = true;
                new_error_appeared = !detected_errors.is_empty();
                self.trajectory.push_back(DesktopTrajectoryEntry {
                    app: app_clean.clone(),
                    bundle_id: bundle_id.to_string(),
                    title: title_clean.clone(),
                    content_hint: content_hint.clone(),
                    file_hint: file_hint.clone(),
                    detected_errors: detected_errors.clone(),
                    started_unix: first_seen,
                    last_seen_unix: now_unix,
                    dwell_secs: now_unix.saturating_sub(first_seen),
                });
                // Prune trajectory older than 20 minutes or > 24 entries
                let cutoff = now_unix.saturating_sub(1200);
                while self.trajectory.len() > 24
                    || self
                        .trajectory
                        .front()
                        .map(|e| e.last_seen_unix < cutoff)
                        .unwrap_or(false)
                {
                    self.trajectory.pop_front();
                }
                self.situation.last_evidence_unix = now_unix;
            }
        }

        // Track persistent blocker dwell time (>4 min on same error -> high salience + helpfulness!)
        let mut persistent_blocker = false;
        if let Some(first_err) = detected_errors.first() {
            let sig = format!("{app_clean}|{first_err}");
            if self.attention.repeated_blocker_sig == sig {
                if let Some(t0) = self.attention.repeated_blocker_first_unix {
                    if now_unix.saturating_sub(t0) >= 240 {
                        persistent_blocker = true;
                    }
                }
            } else {
                self.attention.repeated_blocker_sig = sig;
                self.attention.repeated_blocker_first_unix = Some(now_unix);
            }
        } else if task_switched {
            self.attention.repeated_blocker_first_unix = None;
            self.attention.repeated_blocker_sig.clear();
        }

        // Zero-token heuristic fallback update so situation is never blank even before/without LLM!
        if self.situation.confidence < 0.35 || (task_switched && self.situation.updated_unix == 0) {
            self.apply_local_heuristic_situation(now_unix);
        }

        // Tier-0 Attention Gate: guard sleep, away/idle, in-flight, cooldown & hourly budget!
        if is_asleep || idle_secs >= 180 || self.attention.in_flight || self.trajectory.is_empty() {
            return None;
        }
        if self.attention.used_in_last_hour(now_unix) >= self.attention.max_updates_per_hour {
            return None;
        }

        let current_tokens = extract_semantic_tokens(&format!("{app_clean} {title_clean} {content_hint}"));
        let overlap = jaccard_similarity(&self.attention.last_tokens, &current_tokens);
        let sig = format!(
            "{}|{}|{}",
            app_clean,
            title_clean.chars().take(48).collect::<String>(),
            detected_errors.first().cloned().unwrap_or_default()
        );

        let mut salience = 0.0_f32;
        let mut reasons: Vec<&str> = Vec::new();
        if task_switched {
            salience += 0.42;
            reasons.push("持续切换窗口/任务");
        }
        if new_error_appeared {
            salience += 0.45;
            reasons.push("出现新报错/异常");
        } else if persistent_blocker {
            salience += 0.35;
            reasons.push("同一卡点持续超过4分钟");
        }
        if !self.attention.last_tokens.is_empty() && overlap < 0.35 {
            salience += 0.32;
            reasons.push("页面/文件内容大幅变化");
        }
        if self.decayed_confidence(now_unix) < 0.42 && self.trajectory.len() >= 2 {
            salience += 0.28;
            reasons.push("认知置信度衰减需刷新");
        }
        if self.attention.last_llm_update_unix == 0 && !self.trajectory.is_empty() {
            salience = salience.max(0.60);
            reasons.push("首次建立情景认知");
        }

        let required_interval = if new_error_appeared || persistent_blocker {
            self.attention.blocker_interval_secs
        } else {
            self.attention.min_interval_secs
        };
        let elapsed_since_llm = now_unix.saturating_sub(self.attention.last_llm_update_unix);
        if self.attention.last_llm_update_unix > 0 && elapsed_since_llm < required_interval {
            return None;
        }
        if sig == self.attention.last_assessed_signature && !persistent_blocker && self.decayed_confidence(now_unix) >= 0.50 {
            return None;
        }
        if salience < self.attention.salience_threshold {
            return None;
        }

        self.attention.last_assessed_signature = sig;
        self.attention.last_tokens = current_tokens;
        self.attention.record_llm_dispatch(now_unix);

        Some(AttentionTriggerPayload {
            reason: reasons.join(" + "),
            salience: salience.min(1.0),
            timeline_text: self.format_trajectory_for_inference(now_unix),
            previous_situation: self.situation.clone(),
            image_paths: Vec::new(),
        })
    }

    /// Applies a Tier-1 LLM structured incremental update into L4 `HostSituationModel`.
    pub fn apply_situation_inference(&mut self, parsed: SituationInferenceJson, now_unix: u64) {
        self.attention.mark_llm_finished();
        if !parsed.current_activity.trim().is_empty() {
            self.situation.current_activity = parsed.current_activity.trim().chars().take(120).collect();
        }
        if !parsed.inferred_goal.trim().is_empty() {
            self.situation.inferred_goal = parsed.inferred_goal.trim().chars().take(120).collect();
        }
        if !parsed.completed_steps.is_empty() {
            self.situation.completed_steps = parsed
                .completed_steps
                .into_iter()
                .map(|s| s.trim().chars().take(80).collect::<String>())
                .filter(|s| !s.is_empty())
                .take(5)
                .collect();
        }
        self.situation.active_blockers = parsed
            .active_blockers
            .into_iter()
            .map(|s| s.trim().chars().take(90).collect::<String>())
            .filter(|s| !s.is_empty())
            .take(3)
            .collect();
        if !parsed.evidence.is_empty() {
            self.situation.evidence = parsed
                .evidence
                .into_iter()
                .map(|s| s.trim().chars().take(80).collect::<String>())
                .filter(|s| !s.is_empty())
                .take(4)
                .collect();
        }
        if !parsed.screen_observation.trim().is_empty() {
            self.situation.screen_observation =
                parsed.screen_observation.trim().chars().take(140).collect();
            self.situation.screen_observed_unix = now_unix;
        }
        let ws_cfg = crate::workstreams::current();
        if ws_cfg.enabled {
            if let Some(upd) = parsed.workstream.as_ref() {
                let blockers = self.situation.active_blockers.clone();
                if let Some(id) =
                    crate::workstreams::apply_update(&mut self.situation.workstreams, upd, &blockers, now_unix, &ws_cfg)
                {
                    self.situation.active_workstream_id = id;
                }
            }
        }
        self.situation.confidence = parsed.confidence.clamp(0.15, 0.96);
        self.situation.updated_unix = now_unix;
        self.situation.last_evidence_unix = now_unix;
        self.note_activity(now_unix);
    }

    /// Appends the current activity to today's running log when it is a new one.
    fn note_activity(&mut self, now_unix: u64) {
        let act = self.situation.current_activity.trim().to_string();
        if act.is_empty() {
            return;
        }
        // Forget entries from previous days (the log is "what you did today").
        let day_start = now_unix.saturating_sub(16 * 3600);
        self.situation.activity_log.retain(|(ts, _)| *ts >= day_start);
        let same_as_last = self.situation.activity_log.last().is_some_and(|(_, last)| {
            jaccard_similarity(&extract_semantic_tokens(last), &extract_semantic_tokens(&act)) >= 0.5
        });
        if same_as_last {
            return;
        }
        self.situation.activity_log.push((now_unix, act));
        while self.situation.activity_log.len() > ACTIVITY_LOG_MAX {
            self.situation.activity_log.remove(0);
        }
    }

    /// Records a periodic screenshot from the shell and decides whether it is time to actually look at it
    /// with a vision model. Looks are rare: every ~5 min while the screen keeps changing, sooner after a
    /// big change, and at least every ~20 min while the host is present; capped per hour.
    #[allow(clippy::too_many_arguments)]
    pub fn ingest_screen_glance(
        &mut self,
        path: &str,
        app: &str,
        title: &str,
        change_score: f32,
        idle_secs: u64,
        is_asleep: bool,
        now_unix: u64,
    ) -> Option<AttentionTriggerPayload> {
        if self.is_privacy_paused(now_unix) || path.trim().is_empty() {
            return None;
        }
        self.recent_glances.push_back(ScreenGlance {
            ts_unix: now_unix,
            path: path.to_string(),
            app: app.trim().to_string(),
            title: title.trim().to_string(),
            change_score,
        });
        while self.recent_glances.len() > 4 {
            self.recent_glances.pop_front();
        }

        // Watch-together has its own eyes; sleeping / away / already thinking -> just keep the frame.
        if self.media_mode == MediaCompanionMode::Video
            || is_asleep
            || idle_secs >= 180
            || self.attention.in_flight
        {
            return None;
        }
        let cutoff = now_unix.saturating_sub(3600);
        while self.glance_looks.front().is_some_and(|&t| t < cutoff) {
            self.glance_looks.pop_front();
        }
        if self.glance_looks.len() >= GLANCE_LOOKS_PER_HOUR {
            return None;
        }
        let since_look = if self.last_glance_look_unix == 0 {
            u64::MAX
        } else {
            now_unix.saturating_sub(self.last_glance_look_unix)
        };
        // Don't pile a look right on top of a fresh text-only update.
        if self.attention.last_llm_update_unix > 0
            && now_unix.saturating_sub(self.attention.last_llm_update_unix) < 60
        {
            return None;
        }
        let reason = if since_look == u64::MAX {
            "第一次看一眼主人的屏幕"
        } else if change_score >= 0.35 && since_look >= GLANCE_LOOK_BIG_CHANGE_SECS {
            "屏幕画面大幅变化"
        } else if change_score >= 0.06 && since_look >= GLANCE_LOOK_MIN_SECS {
            "定时看一眼屏幕"
        } else if since_look >= GLANCE_LOOK_STALE_SECS {
            "好一阵没看屏幕了"
        } else {
            return None;
        };
        if !Path::new(path).exists() {
            return None;
        }

        self.last_glance_look_unix = now_unix;
        self.glance_looks.push_back(now_unix);
        self.attention.in_flight = true;
        self.attention.last_llm_update_unix = now_unix;

        Some(AttentionTriggerPayload {
            reason: reason.to_string(),
            salience: change_score.clamp(0.3, 1.0),
            timeline_text: self.format_trajectory_for_inference(now_unix),
            previous_situation: self.situation.clone(),
            image_paths: vec![path.to_string()],
        })
    }

    /// Newest screenshot still on disk and taken within `max_age_secs` (for chat "看看我在干嘛").
    pub fn latest_screen_glance(&self, max_age_secs: u64, now_unix: u64) -> Option<ScreenGlance> {
        if self.media_mode == MediaCompanionMode::Video {
            return None;
        }
        self.recent_glances
            .iter()
            .rev()
            .find(|g| now_unix.saturating_sub(g.ts_unix) <= max_age_secs && Path::new(&g.path).exists())
            .cloned()
    }

    /// Forget screenshots (privacy pause): the shell deletes the files, the kernel drops its references
    /// and what it saw.
    pub fn forget_screen_glances(&mut self) {
        self.recent_glances.clear();
        self.situation.screen_observation.clear();
        self.situation.screen_observed_unix = 0;
    }

    pub fn apply_local_heuristic_situation(&mut self, now_unix: u64) {
        let Some(latest) = self.trajectory.back() else {
            return;
        };
        let recent_apps: Vec<String> = self
            .trajectory
            .iter()
            .rev()
            .take(4)
            .map(|e| {
                if let Some(f) = &e.file_hint {
                    format!("{}({})", e.app, f)
                } else if !e.title.is_empty() {
                    format!("{}《{}》", e.app, e.title.chars().take(28).collect::<String>())
                } else {
                    e.app.clone()
                }
            })
            .collect();

        let activity = if let Some(f) = &latest.file_hint {
            format!("正在 {} 里处理 {}", latest.app, f)
        } else if !latest.title.is_empty() {
            format!(
                "正在 {} 查看《{}》",
                latest.app,
                latest.title.chars().take(36).collect::<String>()
            )
        } else {
            format!("正在使用 {}", latest.app)
        };
        self.situation.current_activity = activity;
        if self.situation.inferred_goal.is_empty() {
            self.situation.inferred_goal = infer_local_domain_goal(&self.trajectory);
        }
        if !latest.detected_errors.is_empty() {
            self.situation.active_blockers = latest.detected_errors.clone();
        }
        self.situation.evidence = recent_apps;
        self.situation.confidence = if self.trajectory.len() >= 3 { 0.54 } else { 0.40 };
        self.situation.updated_unix = now_unix;
        self.situation.last_evidence_unix = now_unix;
    }

    fn update_flow_metrics(&mut self, idle_secs: u64, now_unix: u64) {
        if idle_secs >= 180 {
            self.situation.flow_depth = 0.0;
            self.situation.interruptibility = 0.05;
            return;
        }
        let dwell_secs = self
            .trajectory
            .back()
            .map(|e| now_unix.saturating_sub(e.started_unix))
            .unwrap_or(0);
        let switches_3m = self
            .recent_switch_timestamps
            .iter()
            .filter(|&&ts| now_unix.saturating_sub(ts) <= 180)
            .count();
        let has_long_blocker = self
            .attention
            .repeated_blocker_first_unix
            .map(|t0| now_unix.saturating_sub(t0) >= 240)
            .unwrap_or(false);

        let active_typing_bonus = if idle_secs <= 12 { 0.35 } else if idle_secs <= 35 { 0.15 } else { -0.25 };
        let dwell_bonus = (dwell_secs as f32 / 300.0).min(0.45);
        let thrash_penalty = (switches_3m.saturating_sub(2) as f32 * 0.08).min(0.28);
        let flow = (0.20 + active_typing_bonus + dwell_bonus - thrash_penalty).clamp(0.05, 0.96);

        let mut interruptibility = (1.0 - flow * 0.85).clamp(0.08, 0.95);
        if idle_secs >= 18 && idle_secs <= 90 {
            interruptibility = (interruptibility + 0.18).min(0.95);
        }
        if has_long_blocker {
            interruptibility = (interruptibility + 0.20).min(0.92);
        }
        self.situation.flow_depth = flow;
        self.situation.interruptibility = interruptibility;
    }

    pub fn format_trajectory_for_inference(&self, now_unix: u64) -> String {
        self.trajectory
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|e| {
                let ago_min = now_unix.saturating_sub(e.last_seen_unix) / 60;
                let dwell_min = (e.dwell_secs / 60).max(1);
                let file_part = e
                    .file_hint
                    .as_deref()
                    .map(|f| format!(" [对象:{f}]"))
                    .unwrap_or_default();
                let err_part = if e.detected_errors.is_empty() {
                    String::new()
                } else {
                    format!(" [报错:{}]", e.detected_errors.join("; "))
                };
                let snippet = if e.content_hint.is_empty() {
                    String::new()
                } else {
                    format!(" | 摘要: {}", e.content_hint.chars().take(110).collect::<String>())
                };
                format!(
                    "- {}分钟前(停留~{}分): [{}] 《{}》{}{}{}",
                    ago_min,
                    dwell_min,
                    e.app,
                    e.title.chars().take(54).collect::<String>(),
                    file_part,
                    err_part,
                    snippet
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Formats L4 Persistent Cognitive Situation State for system prompt injection,
    /// enforcing three-tier confidence discipline so DaFeiYu never hallucinates certainty!
    pub fn situation_prompt_block(&mut self, now_unix: u64) -> String {
        if self.is_privacy_paused(now_unix) {
            return "\n【隐私暂停模式已开启】主人暂时开启了“闭眼捂耳”隐私保护，你此刻看不到屏幕也听不到系统音频，请坦然尊重主人的隐私空间。".to_string();
        }
        let conf = self.decayed_confidence(now_unix);
        if conf < 0.15 || self.situation.updated_unix == 0 {
            return String::new();
        }
        let tone_rule = if conf < 0.45 {
            "把握偏低（<45%）：仅作内心模糊参考，除非主人主动问起否则不要笃定猜测！"
        } else if conf < 0.75 {
            "中等把握（45%~75%）：聊到时请用自然的试探口吻（如「看你刚才好像在折腾…」），不要替主人下结论。"
        } else {
            "高置信度（>=75% 且有连续证据支撑）：可直接顺着主人的任务进展和卡点自然接话关心。"
        };
        let goal = if self.situation.inferred_goal.is_empty() {
            "暂无明确长期目标推断".to_string()
        } else {
            self.situation.inferred_goal.clone()
        };
        let done = if self.situation.completed_steps.is_empty() {
            "暂无".to_string()
        } else {
            self.situation.completed_steps.join("；")
        };
        let blockers = if self.situation.active_blockers.is_empty() {
            "暂无明显卡点".to_string()
        } else {
            self.situation.active_blockers.join("；")
        };
        let ev = if self.situation.evidence.is_empty() {
            "最近窗口轨迹".to_string()
        } else {
            self.situation.evidence.join(" -> ")
        };
        let seen = if !self.situation.screen_observation.is_empty()
            && now_unix.saturating_sub(self.situation.screen_observed_unix) <= 1800
        {
            format!(
                "\n             - 你{}分钟前亲眼瞄了一眼主人的屏幕，看到：{}",
                now_unix.saturating_sub(self.situation.screen_observed_unix) / 60,
                self.situation.screen_observation
            )
        } else {
            String::new()
        };
        let earlier: Vec<String> = self
            .situation
            .activity_log
            .iter()
            .rev()
            .skip(1)
            .take(5)
            .rev()
            .map(|(ts, act)| format!("{} {}", format_local_hhmm(*ts), act))
            .collect();
        let earlier = if earlier.is_empty() {
            String::new()
        } else {
            format!("\n             - 今天早些时候（按时间）：{}", earlier.join("；"))
        };
        let ws_cfg = crate::workstreams::current();
        let lines_block = if ws_cfg.enabled && !self.situation.workstreams.is_empty() {
            format!(
                "\n【主人最近并行在推进的几件事（你长期观察整理的，工作和娱乐都有；聊天时可以从这里理解主人整体在忙什么，别只盯着眼前一小步）】\n{}",
                crate::workstreams::format_for_prompt(
                    &self.situation.workstreams,
                    &self.situation.active_workstream_id,
                    now_unix,
                    &ws_cfg
                )
            )
        } else {
            String::new()
        };
        format!(
            "\n【L4 持续情景认知状态（由多分钟行为链、定时看屏幕与注意力门控持续维护）】\n\
             - 主人此刻大概率在做：{}{seen}\n\
             - 推断目标：{goal}\n\
             - 近期推进/已完成：{done}\n\
             - 观察到的卡点/困难：{blockers}\n\
             - 依据证据：{ev}{earlier}\n\
             - 把握度：{:.0}% · 心流深度：{:.0}% · 适合搭话度：{:.0}%\n\
             - 表达原则：{tone_rule} 你是平时偶尔瞄一眼主人屏幕的小伙伴，不要逐条复述你看到的内容，也别像监工一样汇报。{lines_block}",
            self.situation.current_activity,
            conf * 100.0,
            self.situation.flow_depth * 100.0,
            self.situation.interruptibility * 100.0,
        )
    }

    // -------------------------------------------------------------------------
    // Agency-Driven Music & Video Co-Presence
    // -------------------------------------------------------------------------

    /// Updates passive audio/media telemetry from `SystemAudioListener`.
    #[allow(clippy::too_many_arguments)]
    pub fn update_passive_media(
        &mut self,
        playing: bool,
        source_app: &str,
        track_title: &str,
        bpm: f32,
        energy: f32,
        bass_energy: f32,
        mid_energy: f32,
        treble_energy: f32,
        vibe_label: &str,
        is_video_context: bool,
        lyrics_snippet: &str,
        now_unix: u64,
    ) {
        if self.is_privacy_paused(now_unix) {
            return;
        }
        let was_playing = self.passive_media.playing;
        let inferred_video = is_video_context || looks_like_video_source(source_app, track_title);
        if playing {
            if !was_playing || now_unix.saturating_sub(self.passive_media.updated_unix) > 25 {
                self.passive_media.started_playing_unix = now_unix;
            }
            self.passive_media.playing = true;
            self.passive_media.source_app = source_app.trim().to_string();
            self.passive_media.track_title = track_title.trim().to_string();
            self.passive_media.bpm = bpm;
            self.passive_media.energy = energy;
            self.passive_media.bass_energy = bass_energy;
            self.passive_media.mid_energy = mid_energy;
            self.passive_media.treble_energy = treble_energy;
            self.passive_media.vibe_label = vibe_label.trim().to_string();
            self.passive_media.is_video_context = inferred_video;
            self.passive_media.updated_unix = now_unix;

            // Keep active companion title fresh if track switched mid-session
            if self.media_mode != MediaCompanionMode::Off {
                if !self.passive_media.track_title.is_empty() {
                    if self.media_title.as_deref() != Some(self.passive_media.track_title.as_str()) {
                        self.media_title = Some(self.passive_media.track_title.clone());
                        if self.session_highlights.len() < 6 {
                            self.session_highlights
                                .push(format!("切到《{}》", self.passive_media.track_title));
                        }
                    }
                }
                if !self.passive_media.source_app.is_empty() {
                    self.media_target_app = Some(self.passive_media.source_app.clone());
                }
            }
            if !lyrics_snippet.trim().is_empty() && self.media_mode != MediaCompanionMode::Off {
                self.push_transcript_chunk(lyrics_snippet, now_unix);
            }
        } else {
            self.passive_media.playing = false;
            self.passive_media.last_stopped_unix = now_unix;
            self.passive_media.updated_unix = now_unix;
        }
    }

    /// Ingests a rolling keyframe PNG and/or local `mlx_whisper` transcript chunk while actively co-watching/co-listening.
    pub fn ingest_video_frame_digest(
        &mut self,
        source_app: &str,
        window_title: &str,
        frame_path: Option<String>,
        transcript_chunk: &str,
        now_unix: u64,
    ) {
        if self.is_privacy_paused(now_unix) || self.media_mode == MediaCompanionMode::Off {
            if let Some(p) = frame_path {
                let _ = std::fs::remove_file(p);
            }
            return;
        }
        if !source_app.trim().is_empty() {
            self.media_target_app = Some(source_app.trim().to_string());
        }
        if !window_title.trim().is_empty() {
            let new_title = window_title.trim().to_string();
            // A keyframe from a differently-titled window means the host switched videos:
            // the old subtitle timeline would only confuse what this one is about.
            // Compare against the title of the last *keyframe* (not media_title, which the audio
            // probe may already have updated) to notice that the host switched videos.
            if frame_path.is_some() {
                if self.watched_title.as_deref().is_some_and(|t| t != new_title) {
                    self.forget_previous_video(now_unix);
                }
                if self.watched_title.is_none() {
                    self.video_segment_started_unix = now_unix;
                }
                self.watched_title = Some(new_title.clone());
            }
            self.media_title = Some(new_title);
        }
        if let Some(path) = frame_path {
            if !path.trim().is_empty() && Path::new(&path).exists() {
                self.recent_keyframes.push_back((now_unix, path));
                while self.recent_keyframes.len() > 3 {
                    if let Some((_, old)) = self.recent_keyframes.pop_front() {
                        let _ = std::fs::remove_file(old);
                    }
                }
            }
        }
        if !transcript_chunk.trim().is_empty() {
            self.push_transcript_chunk(transcript_chunk, now_unix);
        }
    }

    /// Host switched to another video: drop the old video's frames and subtitle timeline
    /// so she doesn't keep talking about what was on screen before.
    fn forget_previous_video(&mut self, now_unix: u64) {
        self.stash_video_digest(now_unix);
        self.recent_transcript.clear();
        for (_, p) in self.recent_keyframes.drain(..) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Queue what was seen/heard/said about the current video for memory digestion.
    fn stash_video_digest(&mut self, now_unix: u64) {
        let Some(title) = self.watched_title.clone().or_else(|| self.media_title.clone()) else {
            return;
        };
        let duration = now_unix.saturating_sub(self.video_segment_started_unix);
        if self.recent_transcript.len() >= 3 || !self.watch_comments.is_empty() {
            self.pending_video_digests.push(VideoDigestInput {
                title,
                source_app: self.media_target_app.clone().unwrap_or_default(),
                duration_secs: duration,
                transcript: self.recent_transcript.iter().map(|(_, s)| s.clone()).collect(),
                comments: std::mem::take(&mut self.watch_comments),
            });
        }
        self.watch_comments.clear();
        self.video_segment_started_unix = now_unix;
    }

    pub fn take_pending_video_digests(&mut self) -> Vec<VideoDigestInput> {
        std::mem::take(&mut self.pending_video_digests)
    }

    pub fn record_watch_comment(&mut self, text: &str) {
        self.watch_comments.push(text.chars().take(80).collect());
        if self.watch_comments.len() > 20 {
            self.watch_comments.remove(0);
        }
        if self.session_highlights.len() < 10 {
            self.session_highlights.push(format!("她的吐槽：{}", text.chars().take(50).collect::<String>()));
        }
    }

    fn push_transcript_chunk(&mut self, raw: &str, now_unix: u64) {
        let clean = raw.trim().replace('\n', " ");
        if clean.chars().count() < 2 {
            return;
        }
        let clean: String = clean.chars().take(180).collect();
        // Subtitle OCR re-reads the same line across frames, often partially:
        // skip repeats, and let a longer reading replace its own prefix.
        let mut replaced = false;
        for (ts, prev) in self.recent_transcript.iter_mut().rev().take(6) {
            if prev == &clean || prev.contains(clean.as_str()) {
                return;
            }
            if clean.contains(prev.as_str()) {
                *prev = clean.clone();
                *ts = now_unix;
                replaced = true;
                break;
            }
        }
        if !replaced {
            self.recent_transcript.push_back((now_unix, clean.clone()));
        }
        // Keep ~10 minutes so she can follow what the video is building up to, not just the last line.
        let cutoff = now_unix.saturating_sub(600);
        while self.recent_transcript.len() > 90
            || self
                .recent_transcript
                .front()
                .map(|(ts, _)| *ts < cutoff)
                .unwrap_or(false)
        {
            self.recent_transcript.pop_front();
        }
        if self.session_highlights.len() < 6 && clean.chars().count() >= 10 {
            self.session_highlights
                .push(clean.chars().take(60).collect());
        }
    }

    /// Returns up to `max_count` latest rolling video keyframe paths that still exist on disk.
    pub fn latest_video_keyframes(&self, max_count: usize, now_unix: u64) -> Vec<String> {
        if self.media_mode != MediaCompanionMode::Video {
            return Vec::new();
        }
        self.recent_keyframes
            .iter()
            .rev()
            .filter(|(ts, p)| now_unix.saturating_sub(*ts) <= 60 && Path::new(p).exists())
            .take(max_count)
            .map(|(_, p)| p.clone())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    /// Vision inputs for "watch together": the shell's storyboard grids (3x3 contact sheets of the last
    /// few minutes, oldest first) plus the single newest full keyframe. Returns (paths, description for the prompt).
    pub fn video_vision_inputs(&self, now_unix: u64) -> (Vec<String>, String) {
        let latest = self.latest_video_keyframes(1, now_unix);
        let Some(latest_path) = latest.first() else {
            return (Vec::new(), String::new());
        };
        let mut paths: Vec<String> = Vec::new();
        if let Some(dir) = Path::new(latest_path).parent() {
            for name in ["storyboard_1.jpg", "storyboard_2.jpg"] {
                let p = dir.join(name);
                let fresh = std::fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() <= 60);
                if fresh {
                    paths.push(p.to_string_lossy().into_owned());
                }
            }
        }
        let boards = paths.len();
        paths.push(latest_path.clone());
        let desc = if boards == 0 {
            "1 张最新视频画面".to_string()
        } else {
            format!(
                "{boards} 张分镜宫格图（每张最多 3×3 格，按从左到右、从上到下的时间顺序排列，第 1 张更早、第 2 张更近，每格左上角标着距现在多少秒）+ 1 张最新画面大图"
            )
        };
        (paths, desc)
    }

    /// Explicit host invitation or dismissal (from chat or MenuBar command).
    pub fn apply_host_media_command(
        &mut self,
        mode: MediaCompanionMode,
        target_app: Option<String>,
        title: Option<String>,
        invited: bool,
        now_unix: u64,
    ) -> MediaTransitionOutcome {
        if mode != MediaCompanionMode::Off && self.is_privacy_paused(now_unix) {
            return MediaTransitionOutcome {
                changed: false,
                status_msg: self.media_status_message(),
                mode: self.media_mode,
                invited_by_host: self.invited_by_host,
                announcement: None,
                completed_session: None,
            };
        }
        let resolved_app = target_app
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                if !self.passive_media.source_app.is_empty() {
                    Some(self.passive_media.source_app.clone())
                } else {
                    self.trajectory.back().map(|e| e.app.clone())
                }
            });
        let resolved_title = title
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                if !self.passive_media.track_title.is_empty() {
                    Some(self.passive_media.track_title.clone())
                } else {
                    self.trajectory
                        .back()
                        .map(|e| e.title.clone())
                        .filter(|t| !t.is_empty())
                }
            });

        let (reason, expires) = match mode {
            MediaCompanionMode::Off => (
                "已退出一起听/看，回到自己的节奏啦~".to_string(),
                None,
            ),
            MediaCompanionMode::Music => (
                if invited {
                    "应主人邀请，戴上耳机一起听歌！".to_string()
                } else {
                    "觉得这首挺抓耳朵，凑过来听一会儿~".to_string()
                },
                if invited {
                    Some(now_unix.saturating_add(7200))
                } else {
                    Some(now_unix.saturating_add(720))
                },
            ),
            MediaCompanionMode::Video => (
                if invited {
                    "应主人邀请，端好小板凳一起看视频！".to_string()
                } else {
                    "瞄到这个视频挺有意思，凑过来瞄两眼~".to_string()
                },
                if invited {
                    Some(now_unix.saturating_add(7200))
                } else {
                    Some(now_unix.saturating_add(840))
                },
            ),
        };

        self.set_media_mode_internal(
            mode,
            invited,
            resolved_app,
            resolved_title,
            reason,
            expires,
            now_unix,
            false,
        )
    }

    /// Evaluates whether DaFeiYu autonomously wants to join currently playing music/video,
    /// OR whether an active session should naturally end (media stopped / timeout / sleepy / saturated).
    #[allow(clippy::too_many_arguments)]
    pub fn tick_media_agency(
        &mut self,
        snap: &ModulatorSnapshot,
        taste_resonance: f32,
        is_asleep: bool,
        is_surfing: bool,
        host_chat_receptivity: f32,
        now_unix: u64,
    ) -> Option<MediaTransitionOutcome> {
        if self.is_privacy_paused(now_unix) || is_asleep {
            if self.media_mode != MediaCompanionMode::Off {
                let reason = if is_asleep {
                    "困得睡着啦，悄悄摘下耳机退出共赏".to_string()
                } else {
                    "隐私暂停中，先退出共赏".to_string()
                };
                return Some(self.set_media_mode_internal(
                    MediaCompanionMode::Off,
                    false,
                    None,
                    None,
                    reason,
                    None,
                    now_unix,
                    false,
                ));
            }
            return None;
        }

        // 1a. Joined as "music" but the sound turns out to come from a video (e.g. a song inside a
        // Bilibili video): switch to watching instead of dancing to people talking.
        if self.media_mode == MediaCompanionMode::Music
            && self.passive_media.playing
            && self.passive_media.is_video_context
            && now_unix.saturating_sub(self.passive_media.updated_unix) <= 16
        {
            let invited = self.invited_by_host;
            let expires = self.media_expires_at_unix;
            let app = (!self.passive_media.source_app.is_empty())
                .then(|| self.passive_media.source_app.clone());
            let title = (!self.passive_media.track_title.is_empty())
                .then(|| self.passive_media.track_title.clone());
            return Some(self.set_media_mode_internal(
                MediaCompanionMode::Video,
                invited,
                app,
                title,
                "原来是在放视频呀，摘下耳机改成一起看~".to_string(),
                expires,
                now_unix,
                true,
            ));
        }

        // 1. Lifecycle check for an active session
        if self.media_mode != MediaCompanionMode::Off {
            let media_silent_secs = if self.passive_media.playing
                && now_unix.saturating_sub(self.passive_media.updated_unix) <= 22
            {
                0
            } else {
                let last_act = self
                    .passive_media
                    .updated_unix
                    .max(self.media_started_unix);
                now_unix.saturating_sub(last_act)
            };

            let stop_grace = if self.media_mode == MediaCompanionMode::Video {
                120
            } else {
                55
            };
            let expired = self
                .media_expires_at_unix
                .map(|exp| now_unix >= exp)
                .unwrap_or(false);
            let autonomous_tired_or_full = !self.invited_by_host
                && (snap.sleep_drive >= 0.86 || snap.social_saturation >= 0.84);

            // Don't kick out an invited session during the first 90s while user is still hitting play!
            let past_startup_grace = now_unix.saturating_sub(self.media_started_unix) >= 90;
            if expired
                || autonomous_tired_or_full
                || (past_startup_grace && media_silent_secs >= stop_grace)
            {
                let reason = if autonomous_tired_or_full {
                    "听/看够一会儿啦，有点困或者想自己静静，先去忙自己的小事~".to_string()
                } else if expired {
                    "陪听/陪看这段时间挺开心的，先溜回去做自己的事啦~".to_string()
                } else {
                    "好像暂停/放完啦，我也先摘下耳机歇会儿~".to_string()
                };
                return Some(self.set_media_mode_internal(
                    MediaCompanionMode::Off,
                    false,
                    None,
                    None,
                    reason,
                    None,
                    now_unix,
                    false,
                ));
            }
            return None;
        }

        // 2. Autonomous decision when currently Off and media is playing steadily >= 18s
        if is_surfing || now_unix < self.media_cooldown_until_unix {
            return None;
        }
        let media_fresh = self.passive_media.playing
            && now_unix.saturating_sub(self.passive_media.updated_unix) <= 16
            && now_unix.saturating_sub(self.passive_media.started_playing_unix) >= 18;
        if !media_fresh {
            return None;
        }

        let target_mode = if self.passive_media.is_video_context {
            MediaCompanionMode::Video
        } else {
            MediaCompanionMode::Music
        };
        let media_sig = format!(
            "{}|{}|{}",
            target_mode.as_str(),
            self.passive_media.source_app,
            self.passive_media.track_title
        );
        if media_sig == self.media_decline_sig && now_unix < self.media_decline_until_unix {
            return None;
        }

        let score = compute_autonomous_media_willingness(
            snap,
            &self.passive_media,
            taste_resonance,
            host_chat_receptivity,
            &media_sig,
            now_unix,
        );

        if score < 0.62 {
            // Consciously decides NOT to join this track/video right now (re-evaluate after 10 min or on new track)
            self.media_decline_sig = media_sig;
            self.media_decline_until_unix = now_unix.saturating_add(600);
            return None;
        }

        // Bounded autonomous session: 8 to 14 minutes
        let duration_secs = 480 + (deterministic_hash(&media_sig, now_unix / 3600) % 361);
        let title_opt = (!self.passive_media.track_title.is_empty())
            .then(|| self.passive_media.track_title.clone());
        let app_opt = (!self.passive_media.source_app.is_empty())
            .then(|| self.passive_media.source_app.clone());

        let (reason, announce_text, announce_mood) = match target_mode {
            MediaCompanionMode::Music => {
                let label = title_opt
                    .as_deref()
                    .map(|t| format!("《{t}》"))
                    .unwrap_or_else(|| "你正在放的这首".to_string());
                let line = if self.passive_media.bpm >= 106.0 {
                    format!("🎧 诶，{label}这鼓点挺抓耳朵的，我凑过来戴耳机跟你听一会儿~")
                } else {
                    format!("🎧 {label}听着挺舒服，我也戴上耳机蹭一会儿歌~")
                };
                (
                    format!("自主决定凑过来一起听 {label}"),
                    line,
                    "play_headphones".to_string(),
                )
            }
            MediaCompanionMode::Video => {
                let label = title_opt
                    .as_deref()
                    .map(|t| format!("《{t}》"))
                    .unwrap_or_else(|| "你开着的这个视频".to_string());
                (
                    format!("自主决定凑过来一起看 {label}"),
                    format!("🍿 瞄到你在看{label}感觉挺有意思，我也端小板凳凑过来看一会儿~"),
                    "aff_peek".to_string(),
                )
            }
            MediaCompanionMode::Off => unreachable!(),
        };

        // Respect host deep focus: if flow_depth is very high, join quietly without an intrusive bubble!
        let allow_bubble = self.situation.interruptibility >= 0.35;
        let mut outcome = self.set_media_mode_internal(
            target_mode,
            false,
            app_opt,
            title_opt,
            reason,
            Some(now_unix.saturating_add(duration_secs)),
            now_unix,
            false,
        );
        if allow_bubble {
            outcome.announcement = Some((announce_text, announce_mood));
        }
        Some(outcome)
    }

    #[allow(clippy::too_many_arguments)]
    fn set_media_mode_internal(
        &mut self,
        next_mode: MediaCompanionMode,
        invited: bool,
        target_app: Option<String>,
        title: Option<String>,
        reason: String,
        expires_at_unix: Option<u64>,
        now_unix: u64,
        suppress_cooldown: bool,
    ) -> MediaTransitionOutcome {
        let prev_mode = self.media_mode;
        let mut completed_session = None;

        if prev_mode != MediaCompanionMode::Off && prev_mode != next_mode {
            let duration = now_unix.saturating_sub(self.media_started_unix);
            if duration >= 60 {
                completed_session = Some(CompletedMediaSession {
                    mode: prev_mode,
                    invited_by_host: self.invited_by_host,
                    title: self
                        .media_title
                        .clone()
                        .unwrap_or_else(|| "未命名音视频".to_string()),
                    source_app: self
                        .media_target_app
                        .clone()
                        .unwrap_or_else(|| "系统媒体".to_string()),
                    duration_secs: duration,
                    highlights: self.session_highlights.clone(),
                    vibe_label: self.passive_media.vibe_label.clone(),
                });
            }
            if prev_mode == MediaCompanionMode::Video {
                self.stash_video_digest(now_unix);
            }
            self.wipe_watch_frames();
            self.recent_transcript.clear();
            self.watched_title = None;
            self.watch_comments.clear();
            self.session_highlights.clear();
            if next_mode == MediaCompanionMode::Off && !suppress_cooldown {
                // Cooldown 25 minutes after leaving so DaFeiYu never oscillates in and out!
                self.media_cooldown_until_unix = now_unix.saturating_add(1500);
            }
        }

        let changed = prev_mode != next_mode || self.invited_by_host != invited;
        self.media_mode = next_mode;
        self.invited_by_host = if next_mode == MediaCompanionMode::Off {
            false
        } else {
            invited
        };
        if next_mode != MediaCompanionMode::Off {
            if prev_mode != next_mode {
                self.media_started_unix = now_unix;
            }
            self.media_target_app = target_app;
            self.media_title = title;
            self.media_expires_at_unix = expires_at_unix;
            self.media_cooldown_until_unix = 0;
        } else {
            self.media_target_app = None;
            self.media_title = None;
            self.media_expires_at_unix = None;
        }
        self.media_reason = reason;

        MediaTransitionOutcome {
            changed,
            status_msg: self.media_status_message(),
            mode: self.media_mode,
            invited_by_host: self.invited_by_host,
            announcement: None,
            completed_session,
        }
    }

    /// Formats music/video co-presence state (or passive background ear awareness) for system prompt injection.
    pub fn media_prompt_block(&mut self, now_unix: u64) -> String {
        if self.is_privacy_paused(now_unix) {
            return String::new();
        }
        let media_fresh = self.passive_media.playing
            && now_unix.saturating_sub(self.passive_media.updated_unix) <= 22;

        match self.media_mode {
            MediaCompanionMode::Music => {
                let track = self
                    .media_title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|t| format!("《{t}》"))
                    .unwrap_or_else(|| "（未读到具体歌名，只听着实时节奏）".to_string());
                let src = self
                    .media_target_app
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("系统音频");
                let bpm_str = if self.passive_media.bpm >= 55.0 {
                    format!("约 {:.0} BPM", self.passive_media.bpm)
                } else {
                    "节奏轻缓/自由拍".to_string()
                };
                let transcript_lines = self.recent_transcript_block();
                let origin = if self.invited_by_host {
                    "主人邀请你一起听"
                } else {
                    "你自己觉得好听凑过来一起听的"
                };
                format!(
                    "\n【你此刻正处于「共同听歌」状态（{origin} · 正在戴耳机跟着节拍摇摆）】\n\
                     - 正在听：{track}（来源：{src}）\n\
                     - 实时听感：{bpm_str} · {}（低音鼓点 {:.0}% · 中频人声 {:.0}% · 高频明亮度 {:.0}% · 响度 {:.0}%）{transcript_lines}\n\
                     - 诚实边界：你能真实感受到鼓点、快慢节奏和氛围（如有本地转写歌词片段也可结合聊）；如果未转写出具体词句，绝不瞎编歌词，大方聊曲风、节奏感受和你的独立审美喜好！",
                    if self.passive_media.vibe_label.is_empty() {
                        "节奏律动"
                    } else {
                        self.passive_media.vibe_label.as_str()
                    },
                    self.passive_media.bass_energy * 100.0,
                    self.passive_media.mid_energy * 100.0,
                    self.passive_media.treble_energy * 100.0,
                    self.passive_media.energy * 100.0,
                )
            }
            MediaCompanionMode::Video => {
                let title = self
                    .media_title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|t| format!("《{t}》"))
                    .unwrap_or_else(|| "主人当前播放的视频".to_string());
                let src = self
                    .media_target_app
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("视频窗口");
                let origin = if self.invited_by_host {
                    "主人邀请你一起看"
                } else {
                    "你自己觉得有意思凑过来一起看的"
                };
                let (vision_paths, vision_desc) = self.video_vision_inputs(now_unix);
                let frame_note = if vision_paths.is_empty() {
                    "还没截到画面".to_string()
                } else {
                    format!("已同步：{vision_desc}")
                };
                // Only a title and nothing seen/heard yet: forbid filling the gap from general knowledge.
                let blind_note = if vision_paths.is_empty() && self.recent_transcript.is_empty() {
                    "\n- ⚠️ 你现在还没截到这期视频的任何画面，也没听到任何台词，只知道标题。不许根据标题和常识去编视频讲了什么；如实说你刚凑过来、还在跟上，可以聊对标题的好奇或期待。"
                } else if self.recent_transcript.is_empty() {
                    "\n- ⚠️ 还没转写到任何台词/字幕，你只看到了画面截图：只聊画面里确实能看到的东西，不要用常识脑补视频的论点和情节。"
                } else {
                    ""
                };
                let transcript_lines = self.recent_transcript_block();
                format!(
                    "\n【你此刻正处于「一起看视频」共赏状态（{origin}）】\n\
                     - 正在看的视频：{title}（窗口：{src} · {frame_note}）{transcript_lines}{blind_note}\n\
                     - 怎么看懂这个视频（按可信度排序）：\n                       1) 标题是主题锚点：先从标题判断这是什么类型的视频（解说/盘点/评测/攻略/vlog/剧集/MV…）、在讲什么对象；\n                       2) 字幕/台词时间线是内容主线：视频「在说什么」以它为准，把前后几句串起来理解，而不是只看最后一句；你对这个话题的背景知识只能用来理解，不能当成视频说过的内容讲出来；\n                       3) 画面靠分镜宫格图看前后变化、靠最新大图看当前细节：它们只是采样截图，用来补充理解，不要盯着偶然入镜的物品展开；\n                       4) 分清讲述者和内容：解说/评测类视频里，对着镜头说话的真人（坐沙发、坐桌前、出镜主播）是 UP 主/主持人，穿插的游戏或影视片段才是被讲的内容，别把主持人当成游戏/剧里的角色；\n                       5) 画面上方滚动的短句多半是弹幕，是观众评论，不是视频内容本身。\n                     - 互动原则：先抓住这期视频的主题和观点，再像一起看的朋友那样聊你对内容的真实看法；拿不准是什么时就直说或问主人，不要硬编；如果画面因 DRM 保护黑屏或还没截到新画面，如实说明，绝不瞎编没看到的剧情！\n\
                     - 专注一起看：回复主人时只围绕这期视频和主人刚说的话；不要主动扯无关的日常话题、你自己的事情或以前聊过的内容，除非主人自己提起。"
                )
            }
            MediaCompanionMode::Off => {
                if !media_fresh {
                    return String::new();
                }
                let kind = if self.passive_media.is_video_context {
                    "视频/有声节目"
                } else {
                    "背景音乐"
                };
                let title = if self.passive_media.track_title.is_empty() {
                    "系统正在播放声音".to_string()
                } else {
                    format!("《{}》", self.passive_media.track_title)
                };
                format!(
                    "\n【被动余耳感知（你此刻**没有**进入一起听歌/看视频状态，只是隐约听见主人电脑外放了{kind}）】\n\
                     - 远处听见：{title}（约 {:.0} BPM · {}）\n\
                     - 注意：你现在正忙自己或歇着，并没有戴耳机跟拍或盯着看屏幕；如果主人叫你一起听/一起看，或你自己真有兴致，随时可以加入！",
                    self.passive_media.bpm.max(60.0),
                    if self.passive_media.vibe_label.is_empty() {
                        "轻声背景音"
                    } else {
                        self.passive_media.vibe_label.as_str()
                    }
                )
            }
        }
    }

    fn recent_transcript_block(&self) -> String {
        if self.recent_transcript.is_empty() {
            return String::new();
        }
        // Newest lines first until ~2000 chars, then restore chronological order.
        let mut picked: Vec<&str> = Vec::new();
        let mut budget = 2000usize;
        for (_, line) in self.recent_transcript.iter().rev() {
            let n = line.chars().count();
            if n > budget && !picked.is_empty() {
                break;
            }
            budget = budget.saturating_sub(n);
            picked.push(line.as_str());
        }
        picked.reverse();
        format!(
            "\n- 字幕/台词时间线（画面字幕 OCR + 本地语音转写，按时间先后，越往后越新）：\n  {}",
            picked.join("\n  ")
        )
    }
}

/// Parses explicit host invitation or dismissal intents for Music / Video co-presence.
pub fn parse_media_companion_intent(prompt: &str) -> Option<MediaCompanionIntent> {
    let p = prompt.trim().to_lowercase();
    if p.is_empty() {
        return None;
    }

    // 1. Check explicit dismissal / stop first so "别一起看视频了" never matches JoinVideo!
    let leave_phrases = [
        "别看了",
        "不用看了",
        "不要看了",
        "别一起看",
        "退出陪看",
        "退出看视频",
        "别听了",
        "不用一起听",
        "别一起听",
        "退出听歌",
        "关掉听歌",
        "别跟着跳",
        "别跳舞了",
        "你自己玩吧",
        "自己玩去吧",
        "不用陪我看",
        "不用陪我听",
        "结束共赏",
        "stop watching",
        "stop listening",
    ];
    if leave_phrases.iter().any(|k| p.contains(k)) {
        return Some(MediaCompanionIntent::Leave);
    }

    // 2. Video co-watching invitation (exact phrases + natural compositional phrasing like "陪我看这个视频")
    let video_phrases = [
        "一起看视频",
        "一起看这个视频",
        "陪我看视频",
        "陪我看片",
        "一起看片",
        "陪我看剧",
        "一起看剧",
        "陪我看电影",
        "一起看电影",
        "跟我一起看",
        "来一起看",
        "看看这个视频",
        "一起看b站",
        "一起看bilibili",
        "一起看youtube",
        "陪我看番",
        "一起看番",
        "watch together",
        "watch this video",
    ];
    let watch_verbs = ["陪我看", "一起看", "跟我一起看", "跟我看", "来看", "凑过来看"];
    let video_nouns = ["视频", "电影", "剧", "片", "番", "b站", "bilibili", "youtube", "vlog", "纪录片"];
    if video_phrases.iter().any(|k| p.contains(k))
        || (watch_verbs.iter().any(|v| p.contains(v)) && video_nouns.iter().any(|n| p.contains(n)))
    {
        return Some(MediaCompanionIntent::JoinVideo);
    }

    // 3. Music co-listening invitation (exact phrases + natural compositional phrasing like "陪我听一下这首 Suno")
    let music_phrases = [
        "一起听歌",
        "一起听音乐",
        "陪我听歌",
        "陪我听音乐",
        "跟我一起听",
        "来跟我听",
        "来一起听",
        "来听歌",
        "过来听歌",
        "听听我放的",
        "听听这首歌",
        "来听听这首",
        "来蹦迪",
        "一起蹦迪",
        "跟我摇起来",
        "listen with me",
        "listen together",
    ];
    let listen_verbs = ["陪我听", "一起听", "跟我听", "来听", "过来听", "听听"];
    let music_nouns = ["歌", "音乐", "曲", "suno", "这首", "网易云", "spotify", "鼓点", "节奏", "bgm"];
    if music_phrases.iter().any(|k| p.contains(k))
        || (listen_verbs.iter().any(|v| p.contains(v)) && music_nouns.iter().any(|n| p.contains(n)))
    {
        return Some(MediaCompanionIntent::JoinMusic);
    }

    None
}

/// Computes DaFeiYu's authentic biological + personality + taste willingness (0.0..=1.0)
/// to autonomously join currently playing music or video.
pub fn compute_autonomous_media_willingness(
    snap: &ModulatorSnapshot,
    media: &PassiveMediaSignal,
    taste_resonance: f32,
    host_chat_receptivity: f32,
    media_sig: &str,
    now_unix: u64,
) -> f32 {
    // Hard biological self-care vetoes
    if snap.sleep_drive >= 0.80 || snap.stamina < snap.stamina_cap * 0.16 {
        return 0.05;
    }

    let mut score = 0.24
        + snap.social_longing * 0.34
        + snap.curiosity_drive * 0.24
        + snap.dopamine_seeking * 0.16
        + snap.oxytocin_bond * 0.14
        + taste_resonance.clamp(-0.25, 0.30);

    // Gentle chill music is soothing when mildly tired; intense video/fast beats are draining when mentally fatigued
    if snap.mental_fatigue >= 0.72 {
        if !media.is_video_context && media.bpm > 0.0 && media.bpm <= 95.0 {
            score += 0.06;
        } else {
            score -= 0.34;
        }
    }
    if snap.social_saturation >= 0.65 {
        score -= 0.42;
    }
    if snap.autonomy_drive >= 0.78 {
        score -= 0.20;
    }
    if host_chat_receptivity < 0.22 {
        score -= 0.24;
    }

    // Subtle bounded individuality jitter in -0.10..=+0.10 (stable within the same hour & track)
    let h = deterministic_hash(media_sig, now_unix / 3600);
    let jitter = ((h % 201) as f32 / 1000.0) - 0.10;
    (score + jitter).clamp(0.0, 1.0)
}

fn format_local_hhmm(ts_unix: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(ts_unix as i64, 0)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

fn deterministic_hash(s: &str, salt: u64) -> u64 {
    let mut h: u64 = 1469598103934665603 ^ salt.wrapping_mul(0x9e3779b97f4a7c15);
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

pub fn looks_like_video_source(source_app: &str, title: &str) -> bool {
    let s = format!("{} {}", source_app, title).to_lowercase();
    let video_markers = [
        "bilibili",
        "b站",
        "youtube",
        "iina",
        "vlc",
        "quicktime",
        "netflix",
        "disney+",
        "apple tv",
        "iqiyi",
        "youku",
        "tencent video",
        "腾讯视频",
        "爱奇艺",
        "优酷",
        "twitch",
        "vimeo",
        "mpv",
        "plex",
        "infuse",
        "电影",
        "剧集",
        "番剧",
    ];
    let music_overrides = ["music.youtube.com", "suno", "网易云", "qq音乐", "spotify", "apple music"];
    if music_overrides.iter().any(|m| s.contains(m)) {
        return false;
    }
    video_markers.iter().any(|v| s.contains(v))
}

fn titles_closely_match(a: &str, b: &str) -> bool {
    let a_c = a.trim();
    let b_c = b.trim();
    if a_c == b_c {
        return true;
    }
    if a_c.is_empty() || b_c.is_empty() {
        return false;
    }
    let ta = extract_semantic_tokens(a_c);
    let tb = extract_semantic_tokens(b_c);
    jaccard_similarity(&ta, &tb) >= 0.72
}

fn extract_error_signals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let markers = [
        "error[e",
        "error:",
        "traceback",
        "exception",
        "panic",
        "panicked at",
        "failed",
        "syntaxerror",
        "typeerror",
        "unresolved import",
        "cannot find",
        "build failed",
        "compilation failed",
        "segmentation fault",
        "oom",
        "out of memory",
    ];
    for seg in text.split(['|', '\n']) {
        let trimmed = seg.trim();
        if trimmed.len() < 6 {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if markers.iter().any(|m| lower.contains(m)) {
            let short: String = trimmed.chars().take(72).collect();
            if !out.contains(&short) {
                out.push(short);
            }
            if out.len() >= 3 {
                break;
            }
        }
    }
    out
}

fn extract_file_or_domain_hint(app: &str, title: &str, ocr_diff: &str) -> Option<String> {
    let combined = format!("{title} {ocr_diff}");
    let exts = [
        ".rs", ".swift", ".py", ".ts", ".tsx", ".js", ".cpp", ".cu", ".h", ".md", ".pdf", ".pptx",
        ".mrc", ".star", ".tomo", ".pdb", ".cif", ".ipynb", ".toml", ".json",
    ];
    for token in combined.split(|c: char| c.is_whitespace() || matches!(c, '|' | '[' | ']' | '(' | ')' | '《' | '》' | ',' | ';' | '"' | '\'')) {
        let t = token.trim();
        let tl = t.to_lowercase();
        if t.len() >= 4 && t.len() <= 64 && exts.iter().any(|e| tl.ends_with(e)) {
            return Some(t.to_string());
        }
    }
    let app_l = app.to_lowercase();
    if app_l.contains("chimerax") || app_l.contains("imod") || app_l.contains("relion") {
        return Some(format!("{app} 显微/结构分析"));
    }
    None
}

fn compact_content_hint(ocr_diff: &str) -> String {
    ocr_diff
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("感知层级=") && !s.starts_with("后台运行:"))
        .take(3)
        .collect::<Vec<_>>()
        .join(" | ")
        .chars()
        .take(220)
        .collect()
}

fn infer_local_domain_goal(traj: &VecDeque<DesktopTrajectoryEntry>) -> String {
    let joined = traj
        .iter()
        .map(|e| format!("{} {} {}", e.app, e.title, e.content_hint))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if joined.contains("cryo") || joined.contains("tomo") || joined.contains("chimerax") || joined.contains("relion") || joined.contains(".mrc") {
        return "处理 Cryo-ET / 冷冻电镜数据或结构分析".to_string();
    }
    if joined.contains("cargo") || joined.contains(".rs") || joined.contains("xcode") || joined.contains(".swift") {
        return "开发与调试代码工程".to_string();
    }
    if joined.contains("arxiv") || joined.contains(".pdf") || joined.contains("paper") || joined.contains("论文") {
        return "阅读文献或整理科研思路".to_string();
    }
    if joined.contains("powerpoint") || joined.contains(".pptx") || joined.contains("keynote") {
        return "编辑或汇报幻灯片".to_string();
    }
    String::new()
}

fn extract_semantic_tokens(s: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else {
            if cur.chars().count() >= 2 {
                out.insert(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
            if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
                out.insert(ch.to_string());
            }
        }
    }
    if cur.chars().count() >= 2 {
        out.insert(cur);
    }
    out
}

fn jaccard_similarity(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let inter = a.intersection(b).count() as f32;
    let union = a.union(b).count().max(1) as f32;
    inter / union
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_engine() -> SituationAndMediaEngine {
        let tmp = std::env::temp_dir().join(format!("mypet-sit-test-{}", uuid::Uuid::new_v4()));
        SituationAndMediaEngine::new(tmp)
    }

    #[test]
    fn micro_interruption_is_debounced_and_real_switch_triggers_attention_gate() {
        let mut eng = make_engine();
        let t0 = 1_700_000_000_u64;

        // First workspace: Xcode editing brain.rs -> triggers initial situation build
        let trig0 = eng.ingest_desktop_digest(
            "Xcode",
            "com.apple.dt.Xcode",
            "brain.rs — mypet",
            "前台文本: fn handle_user_prompt",
            2,
            false,
            false,
            t0,
        );
        assert!(trig0.is_some(), "Initial workspace must establish situation cognition");
        eng.apply_situation_inference(
            SituationInferenceJson {
                current_activity: "正在 Xcode 中修改 brain.rs".into(),
                inferred_goal: "开发大肥鱼认知模块".into(),
                completed_steps: vec!["打开 brain.rs".into()],
                active_blockers: vec![],
                evidence: vec!["Xcode brain.rs".into()],
                confidence: 0.78,
                screen_observation: String::new(),
                workstream: Some(crate::workstreams::WorkstreamUpdate {
                    title: "大肥鱼认知模块".into(),
                    kind: "工作".into(),
                    ..Default::default()
                }),
            },
            t0 + 2,
        );

        assert_eq!(eng.situation.workstreams.len(), 1);
        assert_eq!(eng.situation.active_workstream_id, eng.situation.workstreams[0].id);
        assert!(eng.situation_prompt_block(t0 + 3).contains("大肥鱼认知模块"));

        // 4-second quick WeChat alt-tab MUST be ignored by hysteresis (<8s) and NEVER pollute trajectory!
        let trig_wechat = eng.ingest_desktop_digest(
            "WeChat",
            "com.tencent.xinWeChat",
            "微信",
            "新消息",
            1,
            false,
            false,
            t0 + 20,
        );
        assert!(trig_wechat.is_none());
        let trig_wechat2 = eng.ingest_desktop_digest(
            "WeChat",
            "com.tencent.xinWeChat",
            "微信",
            "新消息",
            1,
            false,
            false,
            t0 + 24,
        );
        assert!(trig_wechat2.is_none());
        assert_eq!(eng.trajectory.len(), 1, "Short micro-interruption must not pollute L3 chain");

        // Sustained Cryo-ET work (>8s) after interval MUST promote and fire Attention Gate!
        let t1 = t0 + 220;
        assert!(eng
            .ingest_desktop_digest(
                "ChimeraX",
                "edu.ucsf.cgl.ChimeraX",
                "ribosome_tomo_04.mrc",
                "Cryo-ET tomogram visualization",
                3,
                false,
                false,
                t1,
            )
            .is_none());
        let trig_cryo = eng.ingest_desktop_digest(
            "ChimeraX",
            "edu.ucsf.cgl.ChimeraX",
            "ribosome_tomo_04.mrc",
            "Cryo-ET tomogram visualization",
            3,
            false,
            false,
            t1 + 10,
        );
        assert!(trig_cryo.is_some(), "Sustained >8s domain shift should trigger Attention Gate");
        assert_eq!(eng.trajectory.len(), 2);
    }

    #[test]
    fn hourly_token_budget_caps_background_llm_updates() {
        let mut eng = make_engine();
        eng.attention.max_updates_per_hour = 2;
        eng.attention.min_interval_secs = 1;
        eng.attention.blocker_interval_secs = 1;
        let t0 = 1_700_000_000_u64;

        for i in 0..3_u64 {
            let app = format!("App{i}");
            let ts = t0 + i * 30;
            let _ = eng.ingest_desktop_digest(&app, &app, &format!("file_{i}.rs"), "error: failed to compile", 2, false, false, ts);
            eng.attention.mark_llm_finished();
        }
        assert_eq!(eng.attention.used_in_last_hour(t0 + 100), 2);
        let blocked = eng.ingest_desktop_digest(
            "App99",
            "App99",
            "panic.rs",
            "error: panic at line 42",
            2,
            false,
            false,
            t0 + 110,
        );
        assert!(blocked.is_none(), "Hourly token budget must hard-cap background LLM updates");
    }

    #[test]
    fn media_companion_respects_autonomy_sleep_veto_and_host_invitation() {
        let mut eng = make_engine();
        let t0 = 1_700_000_000_u64;
        eng.update_passive_media(
            true,
            "Safari · Suno",
            "Neon Whale Groove",
            124.0,
            0.7,
            0.65,
            0.4,
            0.3,
            "动感舞曲",
            false,
            "",
            t0,
        );
        eng.update_passive_media(
            true,
            "Safari · Suno",
            "Neon Whale Groove",
            124.0,
            0.7,
            0.65,
            0.4,
            0.3,
            "动感舞曲",
            false,
            "",
            t0 + 20,
        );

        // 1. Sleepy DaFeiYu autonomously declines passive music!
        let mut sleepy = ModulatorSnapshot::default();
        sleepy.sleep_drive = 0.85;
        sleepy.social_longing = 0.80;
        sleepy.curiosity_drive = 0.80;
        assert!(eng
            .tick_media_agency(&sleepy, 0.25, false, false, 0.8, t0 + 21)
            .is_none());
        assert_eq!(eng.media_mode, MediaCompanionMode::Off);

        // 2. Host explicit invitation ("来跟我一起听歌") immediately enters Music mode!
        assert_eq!(
            parse_media_companion_intent("大肥鱼来跟我一起听歌吧"),
            Some(MediaCompanionIntent::JoinMusic)
        );
        assert_eq!(
            parse_media_companion_intent("陪我看这个视频"),
            Some(MediaCompanionIntent::JoinVideo)
        );
        assert_eq!(
            parse_media_companion_intent("别看了，你自己玩吧"),
            Some(MediaCompanionIntent::Leave)
        );

        let joined = eng.apply_host_media_command(
            MediaCompanionMode::Music,
            None,
            None,
            true,
            t0 + 30,
        );
        assert!(joined.changed);
        assert_eq!(eng.media_mode, MediaCompanionMode::Music);
        assert!(eng.invited_by_host);

        // 3. Dismissal exits cleanly and arms cooldown
        let left = eng.apply_host_media_command(
            MediaCompanionMode::Off,
            None,
            None,
            false,
            t0 + 120,
        );
        assert_eq!(eng.media_mode, MediaCompanionMode::Off);
        assert!(left.completed_session.is_some());
        assert!(eng.media_cooldown_until_unix > t0 + 120);

        // 4. Fresh & social DaFeiYu after cooldown autonomously decides to join!
        let mut eager = ModulatorSnapshot::default();
        eager.sleep_drive = 0.20;
        eager.stamina = 85.0;
        eager.stamina_cap = 100.0;
        eager.social_longing = 0.82;
        eager.curiosity_drive = 0.78;
        eager.dopamine_seeking = 0.75;
        eager.oxytocin_bond = 0.72;
        eager.social_saturation = 0.15;
        let t_after = eng.media_cooldown_until_unix + 30;
        eng.update_passive_media(
            true,
            "Safari · Bilibili",
            "深海热泉与冷冻电镜科普",
            0.0,
            0.4,
            0.2,
            0.5,
            0.3,
            "人声讲解",
            true,
            "",
            t_after,
        );
        eng.update_passive_media(
            true,
            "Safari · Bilibili",
            "深海热泉与冷冻电镜科普",
            0.0,
            0.4,
            0.2,
            0.5,
            0.3,
            "人声讲解",
            true,
            "",
            t_after + 22,
        );
        let auto_join = eng.tick_media_agency(&eager, 0.25, false, false, 0.8, t_after + 23);
        assert!(auto_join.is_some(), "Fresh curious DaFeiYu should autonomously join resonant video");
        assert_eq!(eng.media_mode, MediaCompanionMode::Video);
        assert!(!eng.invited_by_host);
    }

    #[test]
    fn co_watching_prompt_keeps_replies_on_the_video() {
        let mut eng = make_engine();
        let t0 = 1_700_000_000_u64;
        assert!(!eng.media_prompt_block(t0).contains("专注一起看"));

        eng.apply_host_media_command(MediaCompanionMode::Video, None, Some("Test".into()), true, t0);
        assert_eq!(eng.media_mode, MediaCompanionMode::Video);
        assert!(eng.media_prompt_block(t0 + 1).contains("专注一起看"));
    }
    #[test]
    fn privacy_pause_wipes_watch_frames_and_blocks_ingestion() {
        let mut eng = make_engine();
        std::fs::create_dir_all(&eng.watch_frames_dir).unwrap();
        let fpath = eng.watch_frames_dir.join("frame_test.png");
        std::fs::write(&fpath, b"png").unwrap();
        let t0 = 1_700_000_000_u64;

        eng.apply_host_media_command(MediaCompanionMode::Video, None, None, true, t0);
        eng.ingest_video_frame_digest("Bilibili", "Test", Some(fpath.to_string_lossy().to_string()), "台词", t0 + 1);
        assert!(fpath.exists());

        let outcome = eng.set_privacy_pause(true, Some(1800), true, t0 + 5);
        assert!(outcome.is_some());
        assert_eq!(eng.media_mode, MediaCompanionMode::Off);
        assert!(!fpath.exists(), "Privacy pause must physically delete temporary video frames");
        assert!(eng
            .ingest_desktop_digest("Safari", "com.apple.Safari", "Secret", "text", 1, false, false, t0 + 10)
            .is_none());
    }
    #[test]
    fn screen_glances_are_looked_at_sparingly_and_forgotten_on_privacy_pause() {
        let dir = std::env::temp_dir().join(format!("pet-glance-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("glance_1.jpg");
        std::fs::write(&shot, b"jpg").unwrap();
        let shot = shot.to_string_lossy().to_string();
        let mut eng = make_engine();
        let t0 = 1_800_000_000;

        // First glance: she looks once, with the screenshot attached.
        let first = eng
            .ingest_screen_glance(&shot, "Safari", "Rust docs", 1.0, 3, false, t0)
            .expect("first glance should be looked at");
        assert_eq!(first.image_paths, vec![shot.clone()]);
        // While that look is in flight, and shortly after, more glances are only stored.
        assert!(eng.ingest_screen_glance(&shot, "Safari", "Rust docs", 0.5, 3, false, t0 + 60).is_none());
        eng.apply_situation_inference(
            SituationInferenceJson {
                current_activity: "在 Safari 里读 Rust 文档".into(),
                screen_observation: "Rust 标准库 VecDeque 文档页".into(),
                confidence: 0.6,
                ..Default::default()
            },
            t0 + 20,
        );
        assert!(eng.ingest_screen_glance(&shot, "Safari", "Rust docs", 0.1, 3, false, t0 + 120).is_none());
        // Five minutes later with a changed screen she looks again.
        assert!(eng.ingest_screen_glance(&shot, "Xcode", "main.swift", 0.2, 3, false, t0 + 330).is_some());
        eng.attention.mark_llm_finished();
        // Host away -> no look.
        assert!(eng.ingest_screen_glance(&shot, "Xcode", "main.swift", 0.9, 400, false, t0 + 900).is_none());
        assert!(eng.latest_screen_glance(GLANCE_FRESH_SECS, t0 + 900).is_some());
        assert!(eng.situation_prompt_block(t0 + 900).contains("VecDeque"));
        assert_eq!(eng.situation.activity_log.len(), 1);

        eng.set_privacy_pause(true, Some(600), false, t0 + 910);
        assert!(eng.latest_screen_glance(GLANCE_FRESH_SECS, t0 + 910).is_none());
        assert!(eng.situation.screen_observation.is_empty());
        assert!(eng.ingest_screen_glance(&shot, "Xcode", "x", 1.0, 1, false, t0 + 920).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
