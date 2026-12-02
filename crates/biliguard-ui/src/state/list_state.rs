//! Per-domain UI form and filter state structs.

use std::collections::{BTreeMap, BTreeSet};

use biliguard_contract::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoSource {
    Videos,
    Dynamic,
}

#[derive(Clone, Debug)]
pub struct VideosViewState {
    pub search_input: String,
    pub uploader_input: String,
    pub active_query: String,
    pub active_uploader: String,
    pub source: VideoSource,
    pub page: u32,
    pub total_pages: u32,
    pub dynamic_cursors: Vec<Option<String>>,
    pub next_dynamic: Option<String>,
    pub items: Vec<MediaTarget>,
    pub selected_aids: BTreeSet<Aid>,
}

impl Default for VideosViewState {
    fn default() -> Self {
        Self {
            search_input: String::new(),
            uploader_input: String::new(),
            active_query: String::new(),
            active_uploader: String::new(),
            source: VideoSource::Videos,
            page: 1,
            total_pages: 1,
            dynamic_cursors: vec![None],
            next_dynamic: None,
            items: Vec::new(),
            selected_aids: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScansViewState {
    pub show_completed: bool,
    pub tracking: Option<TrackingState>,
    pub tracked_uploader_input: String,
    pub track_mode: TrackingMode,
    pub completed_rows: Vec<ScanRow>,
    pub completed_page: PageIndex,
    pub completed_total: Count,
    pub completed_page_entry: String,
}

impl Default for ScansViewState {
    fn default() -> Self {
        Self {
            show_completed: false,
            tracking: None,
            tracked_uploader_input: String::new(),
            track_mode: TrackingMode::Both,
            completed_rows: Vec::new(),
            completed_page: 0,
            completed_total: 0,
            completed_page_entry: "1".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ListViewState {
    pub rows: Vec<ListRow>,
    pub page: PageIndex,
    pub total: Count,
    pub page_entry: String,
    pub keyword_input: String,
    pub active_keyword: String,
    pub sort_by_score: bool,
    pub oldest_first: bool,
    pub selected_mids: BTreeSet<Mid>,
    pub import_text: String,
    pub manual_note: String,
    // Detections-specific filters
    pub detection_mid: Option<Mid>,
    pub detection_verdict: Option<DetectionClass>,
    pub detection_block: Option<BlockState>,
    pub detection_legacy: bool,
    pub reason_options: Vec<ReasonCount>,
    pub selected_reasons: Vec<ReasonKey>,
    // Candidates-specific
    pub candidates_reviewed: bool,
    // Blacklist-specific
    pub protect_after_unblock: bool,
    pub black_retained_only: bool,
    // Logs-specific
    pub logs_show_actions: bool,
}

impl Default for ListViewState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            page: 0,
            total: 0,
            page_entry: "1".to_string(),
            keyword_input: String::new(),
            active_keyword: String::new(),
            sort_by_score: false,
            oldest_first: false,
            selected_mids: BTreeSet::new(),
            import_text: String::new(),
            manual_note: String::new(),
            detection_mid: None,
            detection_verdict: None,
            detection_block: None,
            detection_legacy: false,
            reason_options: Vec::new(),
            selected_reasons: Vec::new(),
            candidates_reviewed: false,
            protect_after_unblock: true,
            black_retained_only: false,
            logs_show_actions: false,
        }
    }
}

impl ListViewState {
    pub fn total_pages(&self) -> u32 {
        ((self.total.saturating_add(49)) / 50).max(1) as u32
    }

    pub fn reset_for_navigation(&mut self) {
        self.rows.clear();
        self.page = 0;
        self.total = 0;
        self.page_entry = "1".to_string();
        self.keyword_input.clear();
        self.active_keyword.clear();
        self.sort_by_score = false;
        self.oldest_first = false;
        self.selected_mids.clear();
        self.import_text.clear();
        self.manual_note.clear();
        self.detection_mid = None;
        self.detection_verdict = None;
        self.detection_block = None;
        self.detection_legacy = false;
        self.reason_options.clear();
        self.selected_reasons.clear();
        self.candidates_reviewed = false;
        self.black_retained_only = false;
    }
}

#[derive(Clone, Debug, Default)]
pub struct RulesViewState {
    pub engine: Option<EngineSettings>,
    pub draft_config: Option<RuleConfig>,
    pub recheck: Option<RecheckView>,
    pub recheck_video: String,
    pub recheck_mid: String,
    pub recheck_mode: RecheckModeDraft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecheckModeDraft {
    #[default]
    All,
    Missed,
    Uncertain,
}

impl RecheckModeDraft {
    pub fn to_contract(self) -> RecheckMode {
        match self {
            RecheckModeDraft::All => RecheckMode::All,
            RecheckModeDraft::Missed => RecheckMode::Missed,
            RecheckModeDraft::Uncertain => RecheckMode::Uncertain,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugMode {
    #[default]
    Single,
    Batch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatchFormat {
    #[default]
    Jsonl,
    Csv,
}

#[derive(Clone, Debug)]
pub struct DebugViewState {
    pub mode: DebugMode,
    pub batch_format: BatchFormat,
    pub stored_id_input: String,
    pub sample_text: String,
    pub sample_mid: String,
    pub sample_video: String,
    pub sample_nickname: String,
    pub sample_signature: String,
    pub sample_level: String,
    pub sample_is_reply: bool,
    pub sample_loaded: Option<DetectionSample>,
    pub batch_data: String,
    pub results: Vec<DebugResult>,
    pub annotations: BTreeMap<usize, String>,
    pub provider: ModelProvider,
    pub address: String,
    pub model: String,
    pub models: Vec<String>,
    pub model_loading: bool,
    pub model_result: Option<ModelResult>,
    pub model_error: Option<String>,
}

impl Default for DebugViewState {
    fn default() -> Self {
        Self {
            mode: DebugMode::Single,
            batch_format: BatchFormat::Jsonl,
            stored_id_input: String::new(),
            sample_text: String::new(),
            sample_mid: String::new(),
            sample_video: String::new(),
            sample_nickname: String::new(),
            sample_signature: String::new(),
            sample_level: String::new(),
            sample_is_reply: false,
            sample_loaded: None,
            batch_data: String::new(),
            results: Vec::new(),
            annotations: BTreeMap::new(),
            provider: ModelProvider::Ollama,
            address: "http://127.0.0.1:11434".to_string(),
            model: String::new(),
            models: Vec::new(),
            model_loading: false,
            model_result: None,
            model_error: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LoginViewState {
    pub challenge: Option<QrChallenge>,
    pub status: Option<LoginStatus>,
    pub poll_cancel: Option<Cancel>,
    pub qr_dirty: bool,
}

#[derive(Clone, Debug)]
pub struct SettingsViewState {
    pub sync_minutes: u32,
    pub interval_ms: u32,
    pub workers: u32,
    pub unfollow_hours: u32,
    pub automatic: bool,
    pub risk_accepted: bool,
    pub rotate_blacklist: bool,
    pub backups: Vec<BackupInfo>,
    pub loaded: bool,
}

impl Default for SettingsViewState {
    fn default() -> Self {
        Self {
            sync_minutes: 5,
            interval_ms: 800,
            workers: 2,
            unfollow_hours: 24,
            automatic: false,
            risk_accepted: false,
            rotate_blacklist: false,
            backups: Vec::new(),
            loaded: false,
        }
    }
}

impl SettingsViewState {
    pub fn apply_from_settings(&mut self, settings: &Settings) {
        self.sync_minutes = settings.sync_minutes;
        self.interval_ms = settings.interval_ms;
        self.workers = settings.workers;
        self.unfollow_hours = settings.unfollow_hours;
        self.automatic = settings.automatic_armed;
        self.rotate_blacklist = settings.rotate_blacklist;
        self.loaded = true;
    }
}
