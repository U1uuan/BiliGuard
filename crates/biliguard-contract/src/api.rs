use std::{collections::BTreeMap, fmt, path::PathBuf, sync::Arc};

use crate::*;

macro_rules! backend_methods {
    ($generate:ident) => {
        $generate! {
            fn dashboard() -> Dashboard;
            fn tracking() -> TrackingState;
            fn set_tracking(change: TrackingChange) -> TrackingState;
            fn set_ranking(change: RankingChange) -> ();
            fn search_videos(query: VideoSearch, cancel: Cancel) -> VideoPage;
            fn search_dynamics(uploader: String, cursor: Option<String>, cancel: Cancel) -> DynamicPage;
            fn completed_scans(page: PageIndex) -> Page<ScanRow>;
            fn queue_scans(targets: Vec<MediaTarget>) -> ();
            fn update_scan(id: TaskId, op: ScanOp) -> ();
            fn bulk_scans(op: BulkScanOp) -> Count;
            fn set_scan_speed(speed: SpeedPreset) -> ScanSpeed;
            fn set_settings(change: SettingsChange) -> ();
            /// Creates a challenge. The caller polls it with `poll_login` and may invalidate it with `cancel_login`.
            fn begin_login(cancel: Cancel) -> QrChallenge;
            fn poll_login(challenge: ChallengeId, cancel: Cancel) -> LoginStatus;
            fn logout() -> ();
            fn sync(owner: AccountRef, kind: SyncKind, cancel: Cancel) -> ();
            /// Processes the entire selection in order, without the former HTTP 50-account cap.
            ///
            /// Use a fresh `next_batch_id()` per request. Emits progress after each finalized
            /// account and a terminal event; the returned result is authoritative if events lag.
            /// Cancellation prevents later writes and lets any sent write finish verification.
            fn relationships(request: RelationshipRequest, cancel: Cancel) -> BatchResult;
            fn set_retention(owner: AccountRef, mids: Vec<Mid>, retain: bool) -> ();
            fn set_protection(owner: AccountRef, mid: Mid, change: ProtectionChange) -> ();
            fn import_manual(owner: AccountRef, input: String, note: String) -> Count;
            fn review_candidate(owner: AccountRef, mid: Mid, review: ReviewOp) -> ();
            fn remove_unblock_protections(owner: AccountRef, mids: Vec<Mid>, confirmed: bool) -> Count;
            fn protection_names(owner: AccountRef, mids: Vec<Mid>, scope: NameScope, cancel: Cancel) -> BTreeMap<Mid, String>;
            fn list(query: ListQuery, page: PageIndex) -> Page<ListRow>;
            fn select_accounts(owner: AccountRef, filter: SelectionFilter) -> Vec<Mid>;
            fn select_detections(owner: AccountRef, filter: DetectionFilter) -> Vec<Mid>;
            fn import_selection(owner: AccountRef, view: ImportView, input: String) -> Vec<Mid>;
            fn detection_reasons(mid: Option<Mid>, legacy: bool) -> Vec<ReasonCount>;
            fn engine() -> EngineSettings;
            fn set_engine(config: RuleConfig) -> EngineSettings;
            fn stored_comment(id: Rpid) -> DetectionSample;
            fn recheck(offset: Count) -> Option<RecheckView>;
            fn begin_recheck(filter: RecheckFilter) -> RecheckView;
            fn step_recheck(id: RunId) -> RecheckView;
            fn apply_recheck(id: RunId) -> RecheckView;
            fn debug_rules(input: DebugInput) -> Vec<DebugResult>;
            fn annotate(sample: DetectionSample, label: Label) -> ();
            fn local_models(endpoint: ModelEndpoint, cancel: Cancel) -> Vec<String>;
            fn check_model(endpoint: ModelEndpoint, model: String, text: String, cancel: Cancel) -> ModelResult;
            fn backups() -> Vec<BackupInfo>;
            fn create_backup() -> BackupInfo;
            fn cancel_login(challenge: ChallengeId) -> ();
            /// Fetches avatar bytes through the backend's Bilibili CDN policy and cache.
            fn fetch_avatar(url: String, cancel: Cancel) -> Vec<u8>;
            fn local_model_config() -> LocalModelConfig;
            /// Persists the endpoint and selected model for later sessions.
            fn set_local_model_config(config: LocalModelConfig) -> ();
            /// Writes filtered rows to the selected path. On success the file is complete;
            /// on cancel or failure, preserve any existing destination and remove partial output.
            fn export_list_to_file(query: ExportQuery, format: ExportFormat, dest_path: PathBuf, cancel: Cancel) -> ExportSummary;
            /// Writes the annotation JSONL to the selected path with the same commit semantics as list exports.
            fn export_annotations_to_file(dest_path: PathBuf, cancel: Cancel) -> ExportSummary;
            /// Copies a validated backup into the selected destination as a complete file.
            fn export_backup_to_file(name: String, dest_path: PathBuf) -> ();
            /// Signals the composition root to begin graceful shutdown.
            /// Follow the lifecycle events for progress and completion.
            fn request_shutdown() -> ();
        }
    };
}

macro_rules! define_api {
    ($( $(#[$meta:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)*) => {
        /// Backend operations used by the UI. Methods are asynchronous and can run on a worker.
        #[async_trait]
        pub trait BackendApi: Send + Sync + 'static {
            fn subscribe_dashboard(&self) -> Snapshot<Dashboard>;
            fn subscribe_scans(&self) -> Snapshot<Vec<ScanRow>>;
            fn subscribe_events(&self) -> Events;
            fn licenses(&self) -> &'static [LicenseEntry];

            $(
                $(#[$meta])*
                async fn $name(&self $(, $arg: $ty)*) -> Result<$out>;
            )*
        }

        impl Handle {
            $(
                $(#[$meta])*
                pub async fn $name(&self $(, $arg: $ty)*) -> Result<$out> {
                    self.backend.$name($($arg),*).await
                }
            )*
        }
    };
}

/// Cloneable, in-process backend reference. The composition root owns service shutdown.
#[derive(Clone)]
pub struct Handle {
    backend: Arc<dyn BackendApi>,
}

impl Handle {
    pub fn new(backend: Arc<dyn BackendApi>) -> Self {
        Self { backend }
    }

    /// Read the current value first, then await changes. Intermediate values can be coalesced.
    pub fn subscribe_dashboard(&self) -> Snapshot<Dashboard> {
        self.backend.subscribe_dashboard()
    }

    /// Latest active scan snapshot, filtered and capped independently of finished-scan pages.
    pub fn subscribe_scans(&self) -> Snapshot<Vec<ScanRow>> {
        self.backend.subscribe_scans()
    }

    /// Recover from lag using the snapshots and current queries. Batch completion is also
    /// returned by `relationships`, independent of this notification channel.
    pub fn subscribe_events(&self) -> Events {
        self.backend.subscribe_events()
    }

    pub fn licenses(&self) -> &'static [LicenseEntry] {
        self.backend.licenses()
    }
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle").finish_non_exhaustive()
    }
}

backend_methods!(define_api);

#[cfg(test)]
mod tests;
