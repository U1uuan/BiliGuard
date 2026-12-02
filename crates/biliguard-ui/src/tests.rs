//! Comprehensive mock-backend unit & state tests for `biliguard-ui`.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use biliguard_contract::*;
use tokio::sync::{broadcast, watch};

use crate::{
    assets::{build_app_icon_rgba, decode_circular_avatar, qr_color_image},
    default_native_options,
    format::{comment_url, coverage_label, format_count, format_mib, format_unix, video_url},
    state::{AppState, ConfirmAction, Route, RouteTarget, UiMessage},
    theme::build_font_definitions,
};

#[derive(Default)]
struct MockRecorder {
    calls: Vec<String>,
    last_relation_req: Option<RelationshipRequest>,
    shutdown_requested: bool,
}

struct MockBackend {
    dash_tx: watch::Sender<Arc<Dashboard>>,
    scans_tx: watch::Sender<Arc<Vec<ScanRow>>>,
    events_tx: broadcast::Sender<EventEnvelope>,
    recorder: Arc<Mutex<MockRecorder>>,
}

impl MockBackend {
    fn new(account: Option<AccountRef>) -> (Arc<Self>, Handle) {
        let dash = sample_dashboard(account);
        let (dash_tx, _) = watch::channel(Arc::new(dash));
        let (scans_tx, _) = watch::channel(Arc::new(Vec::new()));
        let (events_tx, _) = broadcast::channel(64);
        let backend = Arc::new(Self {
            dash_tx,
            scans_tx,
            events_tx,
            recorder: Arc::new(Mutex::new(MockRecorder::default())),
        });
        let handle = Handle::new(backend.clone());
        (backend, handle)
    }

    fn record(&self, name: &str) {
        self.recorder
            .lock()
            .unwrap()
            .calls
            .push(name.to_string());
    }

    fn push_event(&self, event: BackendEvent) {
        let _ = self.events_tx.send(EventEnvelope {
            sequence: 1,
            at: 1_700_000_000,
            event,
        });
    }
}

fn sample_dashboard(account: Option<AccountRef>) -> Dashboard {
    Dashboard {
        account: AccountState {
            current: account,
            name: account
                .map(|a| format!("User{}", a.mid))
                .unwrap_or_default(),
            face: String::new(),
            logged: account.is_some(),
            expired: false,
            cookie_error: None,
        },
        follow: FollowState {
            status: FollowStatus::Ok,
            error: None,
            expected: 100,
            count: 100,
            last: Some(1_700_000_000),
            complete: true,
        },
        whitelist: 100,
        manual: 5,
        candidates: 12,
        detected_users: 40,
        blocked: 8,
        black_synced: Some(1_700_000_000),
        action_failures: 1,
        queued: 0,
        running: 0,
        cpu_percent: 1.5,
        resident_memory_bytes: 32 * 1_048_576,
        db_bytes: 4 * 1_048_576,
        settings: Settings {
            sync_minutes: 5,
            interval_ms: 800,
            workers: 2,
            unfollow_hours: 24,
            automatic_armed: false,
            rotate_blacklist: false,
        },
        ranking: RankingState {
            enabled: false,
            region: 0,
            next: None,
            message: String::new(),
        },
        scan_alert: None,
        scan_speed: ScanSpeed {
            key: SpeedKey::Preset(SpeedPreset::Balanced),
            label: "均衡".to_string(),
            workers: 2,
            interval_ms: 800,
        },
        scan_speeds: vec![
            ScanSpeed {
                key: SpeedKey::Preset(SpeedPreset::Low),
                label: "低占用".to_string(),
                workers: 1,
                interval_ms: 1600,
            },
            ScanSpeed {
                key: SpeedKey::Preset(SpeedPreset::Balanced),
                label: "均衡".to_string(),
                workers: 2,
                interval_ms: 800,
            },
            ScanSpeed {
                key: SpeedKey::Preset(SpeedPreset::Fast),
                label: "较快".to_string(),
                workers: 4,
                interval_ms: 500,
            },
        ],
    }
}

static MOCK_LICENSES: &[LicenseEntry] = &[LicenseEntry {
    name: "dafeiyu-cleaner (MIT)",
    text: "MIT License",
}];

#[async_trait]
impl BackendApi for MockBackend {
    fn subscribe_dashboard(&self) -> Snapshot<Dashboard> {
        self.dash_tx.subscribe()
    }

    fn subscribe_scans(&self) -> Snapshot<Vec<ScanRow>> {
        self.scans_tx.subscribe()
    }

    fn subscribe_events(&self) -> Events {
        self.events_tx.subscribe()
    }

    fn licenses(&self) -> &'static [LicenseEntry] {
        MOCK_LICENSES
    }

    async fn dashboard(&self) -> Result<Dashboard> {
        self.record("dashboard");
        Ok((*self.dash_tx.borrow().clone()).clone())
    }

    async fn tracking(&self) -> Result<TrackingState> {
        self.record("tracking");
        Ok(TrackingState {
            uploader: None,
            mode: None,
            next: None,
            message: String::new(),
        })
    }

    async fn set_tracking(&self, _change: TrackingChange) -> Result<TrackingState> {
        self.record("set_tracking");
        self.tracking().await
    }

    async fn set_ranking(&self, _change: RankingChange) -> Result<()> {
        self.record("set_ranking");
        Ok(())
    }

    async fn search_videos(&self, query: VideoSearch, _cancel: Cancel) -> Result<VideoPage> {
        self.record("search_videos");
        Ok(VideoPage {
            items: vec![MediaTarget {
                aid: 1001,
                bvid_or_dynamic_label: "BV1xx411c7mD".to_string(),
                title: "测试视频".to_string(),
                mid: 42,
                published: 1_700_000_000,
                expected: 250,
                uploader: Some("测试UP".to_string()),
                scanned: false,
                dynamic: None,
            }],
            page: query.page,
            total_pages: 1,
        })
    }

    async fn search_dynamics(
        &self,
        _uploader: String,
        _cursor: Option<String>,
        _cancel: Cancel,
    ) -> Result<DynamicPage> {
        self.record("search_dynamics");
        Ok(DynamicPage {
            items: Vec::new(),
            next: None,
        })
    }

    async fn completed_scans(&self, page: PageIndex) -> Result<Page<ScanRow>> {
        self.record("completed_scans");
        Ok(Page {
            items: Vec::new(),
            total: 0,
            index: page,
        })
    }

    async fn queue_scans(&self, _targets: Vec<MediaTarget>) -> Result<()> {
        self.record("queue_scans");
        Ok(())
    }

    async fn update_scan(&self, id: TaskId, op: ScanOp) -> Result<()> {
        self.record(&format!("update_scan:{id}:{op:?}"));
        Ok(())
    }

    async fn bulk_scans(&self, op: BulkScanOp) -> Result<Count> {
        self.record(&format!("bulk_scans:{op:?}"));
        Ok(2)
    }

    async fn set_scan_speed(&self, speed: SpeedPreset) -> Result<ScanSpeed> {
        self.record("set_scan_speed");
        Ok(ScanSpeed {
            key: SpeedKey::Preset(speed),
            label: "低占用".to_string(),
            workers: 1,
            interval_ms: 1600,
        })
    }

    async fn set_settings(&self, _change: SettingsChange) -> Result<()> {
        self.record("set_settings");
        Ok(())
    }

    async fn begin_login(&self, _cancel: Cancel) -> Result<QrChallenge> {
        self.record("begin_login");
        Ok(QrChallenge {
            id: 7,
            url: "https://passport.bilibili.com/h5-app/passport/login/scan?qrcode_key=test"
                .to_string(),
            png: Vec::new(),
            expires: 1_700_000_180,
        })
    }

    async fn poll_login(&self, _challenge: ChallengeId, _cancel: Cancel) -> Result<LoginStatus> {
        self.record("poll_login");
        Ok(LoginStatus::Waiting)
    }

    async fn logout(&self) -> Result<()> {
        self.record("logout");
        Ok(())
    }

    async fn sync(&self, _owner: AccountRef, _kind: SyncKind, _cancel: Cancel) -> Result<()> {
        self.record("sync");
        Ok(())
    }

    async fn relationships(
        &self,
        request: RelationshipRequest,
        _cancel: Cancel,
    ) -> Result<BatchResult> {
        self.record("relationships");
        self.recorder.lock().unwrap().last_relation_req = Some(request.clone());
        let results: Vec<ActionResult> = request
            .mids
            .iter()
            .map(|&mid| ActionResult {
                mid,
                status: ActionStatus::Verified,
                detail: "已核验".to_string(),
            })
            .collect();
        Ok(BatchResult {
            batch_id: request.batch_id,
            results,
            stop: None,
            remaining: Vec::new(),
        })
    }

    async fn set_retention(
        &self,
        _owner: AccountRef,
        _mids: Vec<Mid>,
        _retain: bool,
    ) -> Result<()> {
        self.record("set_retention");
        Ok(())
    }

    async fn set_protection(
        &self,
        _owner: AccountRef,
        mid: Mid,
        change: ProtectionChange,
    ) -> Result<()> {
        self.record(&format!("set_protection:{mid}:{change:?}"));
        Ok(())
    }

    async fn import_manual(
        &self,
        _owner: AccountRef,
        _input: String,
        _note: String,
    ) -> Result<Count> {
        self.record("import_manual");
        Ok(1)
    }

    async fn review_candidate(
        &self,
        _owner: AccountRef,
        _mid: Mid,
        _review: ReviewOp,
    ) -> Result<()> {
        self.record("review_candidate");
        Ok(())
    }

    async fn remove_unblock_protections(
        &self,
        _owner: AccountRef,
        mids: Vec<Mid>,
        confirmed: bool,
    ) -> Result<Count> {
        self.record(&format!("remove_unblock_protections:{}:{confirmed}", mids.len()));
        Ok(mids.len() as Count)
    }

    async fn protection_names(
        &self,
        _owner: AccountRef,
        mids: Vec<Mid>,
        _scope: NameScope,
        _cancel: Cancel,
    ) -> Result<BTreeMap<Mid, String>> {
        self.record("protection_names");
        Ok(mids.into_iter().map(|m| (m, format!("用户{m}"))).collect())
    }

    async fn list(&self, _query: ListQuery, page: PageIndex) -> Result<Page<ListRow>> {
        self.record("list");
        Ok(Page {
            items: Vec::new(),
            total: 0,
            index: page,
        })
    }

    async fn select_accounts(
        &self,
        _owner: AccountRef,
        _filter: SelectionFilter,
    ) -> Result<Vec<Mid>> {
        self.record("select_accounts");
        Ok(vec![101, 102])
    }

    async fn select_detections(
        &self,
        _owner: AccountRef,
        _filter: DetectionFilter,
    ) -> Result<Vec<Mid>> {
        self.record("select_detections");
        Ok(vec![201])
    }

    async fn import_selection(
        &self,
        _owner: AccountRef,
        _view: ImportView,
        _input: String,
    ) -> Result<Vec<Mid>> {
        self.record("import_selection");
        Ok(vec![301])
    }

    async fn detection_reasons(
        &self,
        _mid: Option<Mid>,
        _legacy: bool,
    ) -> Result<Vec<ReasonCount>> {
        self.record("detection_reasons");
        Ok(Vec::new())
    }

    async fn engine(&self) -> Result<EngineSettings> {
        self.record("engine");
        Ok(EngineSettings {
            version: 1,
            source: "https://github.com/liyupi/dafeiyu-cleaner".to_string(),
            commit: "abcdef1234567".to_string(),
            threshold: 45,
            config: RuleConfig {
                threshold: 45,
                disabled: Vec::new(),
                custom: Vec::new(),
                avatar: false,
                fingerprints: false,
            },
            rules: Vec::new(),
        })
    }

    async fn set_engine(&self, config: RuleConfig) -> Result<EngineSettings> {
        self.record("set_engine");
        let mut settings = self.engine().await?;
        settings.threshold = config.threshold;
        settings.config = config;
        Ok(settings)
    }

    async fn stored_comment(&self, id: Rpid) -> Result<DetectionSample> {
        self.record(&format!("stored_comment:{id}"));
        Ok(DetectionSample {
            text: "测试评论正文".to_string(),
            nickname: Some("测试昵称".to_string()),
            signature: None,
            mid: Some(501),
            comment_id: Some(id),
            video: Some("BV1xx411c7mD".to_string()),
            posted: Some(1_700_000_000),
            history: Vec::new(),
            level: Some(2),
            verify: None,
            vip: None,
            avatar_blue: None,
            is_reply: false,
            is_up: false,
        })
    }

    async fn recheck(&self, _offset: Count) -> Result<Option<RecheckView>> {
        self.record("recheck");
        Ok(None)
    }

    async fn begin_recheck(&self, _filter: RecheckFilter) -> Result<RecheckView> {
        self.record("begin_recheck");
        Ok(RecheckView {
            run: RecheckRun {
                id: 1,
                version: 1,
                processed: 0,
                changed: 0,
                status: RecheckStatus::Running,
            },
            changes: Vec::new(),
            offset: 0,
            total_differences: 0,
            added: 0,
            removed: 0,
        })
    }

    async fn step_recheck(&self, id: RunId) -> Result<RecheckView> {
        self.record(&format!("step_recheck:{id}"));
        self.begin_recheck(RecheckFilter {
            video: None,
            mid: None,
            mode: RecheckMode::All,
        })
        .await
    }

    async fn apply_recheck(&self, id: RunId) -> Result<RecheckView> {
        self.record(&format!("apply_recheck:{id}"));
        Ok(RecheckView {
            run: RecheckRun {
                id,
                version: 1,
                processed: 10,
                changed: 2,
                status: RecheckStatus::Applied,
            },
            changes: Vec::new(),
            offset: 0,
            total_differences: 2,
            added: 1,
            removed: 1,
        })
    }

    async fn debug_rules(&self, _input: DebugInput) -> Result<Vec<DebugResult>> {
        self.record("debug_rules");
        Ok(Vec::new())
    }

    async fn annotate(&self, _sample: DetectionSample, _label: Label) -> Result<()> {
        self.record("annotate");
        Ok(())
    }

    async fn local_models(
        &self,
        _endpoint: ModelEndpoint,
        _cancel: Cancel,
    ) -> Result<Vec<String>> {
        self.record("local_models");
        Ok(vec!["qwen2.5:7b".to_string()])
    }

    async fn check_model(
        &self,
        _endpoint: ModelEndpoint,
        _model: String,
        _text: String,
        _cancel: Cancel,
    ) -> Result<ModelResult> {
        self.record("check_model");
        Ok(ModelResult {
            verdict: Label::Ai,
            reason: "测试结论".to_string(),
        })
    }

    async fn backups(&self) -> Result<Vec<BackupInfo>> {
        self.record("backups");
        Ok(Vec::new())
    }

    async fn create_backup(&self) -> Result<BackupInfo> {
        self.record("create_backup");
        Ok(BackupInfo {
            name: "manual-20261202-120000.000000000.db".to_string(),
            size_bytes: 2 * 1_048_576,
            modified: 1_700_000_000,
            kind: BackupKind::Manual,
        })
    }

    async fn cancel_login(&self, _challenge: ChallengeId) -> Result<()> {
        self.record("cancel_login");
        Ok(())
    }

    async fn fetch_avatar(&self, _url: String, _cancel: Cancel) -> Result<Vec<u8>> {
        self.record("fetch_avatar");
        Ok(Vec::new())
    }

    async fn local_model_config(&self) -> Result<LocalModelConfig> {
        self.record("local_model_config");
        Ok(LocalModelConfig {
            endpoint: ModelEndpoint {
                address: "http://127.0.0.1:11434".to_string(),
                provider: ModelProvider::Ollama,
            },
            model: "qwen2.5:7b".to_string(),
        })
    }

    async fn set_local_model_config(&self, _config: LocalModelConfig) -> Result<()> {
        self.record("set_local_model_config");
        Ok(())
    }

    async fn export_list_to_file(
        &self,
        _query: ExportQuery,
        _format: ExportFormat,
        dest_path: PathBuf,
        _cancel: Cancel,
    ) -> Result<ExportSummary> {
        self.record("export_list_to_file");
        Ok(ExportSummary {
            rows: 5,
            path: dest_path,
        })
    }

    async fn export_annotations_to_file(
        &self,
        dest_path: PathBuf,
        _cancel: Cancel,
    ) -> Result<ExportSummary> {
        self.record("export_annotations_to_file");
        Ok(ExportSummary {
            rows: 3,
            path: dest_path,
        })
    }

    async fn export_backup_to_file(&self, _name: String, _dest_path: PathBuf) -> Result<()> {
        self.record("export_backup_to_file");
        Ok(())
    }

    async fn request_shutdown(&self) -> Result<()> {
        self.record("request_shutdown");
        self.recorder.lock().unwrap().shutdown_requested = true;
        Ok(())
    }
}

fn new_test_state(account: Option<AccountRef>) -> (tokio::runtime::Runtime, Arc<MockBackend>, AppState) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (backend, handle) = MockBackend::new(account);
    let state = AppState::new(handle, rt.handle().clone(), Arc::new(|| {}));
    (rt, backend, state)
}

#[test]
fn all_14_routes_and_parameterized_history_work() {
    assert_eq!(Route::ALL.len(), 14);
    for &route in Route::ALL {
        assert!(!route.title().is_empty());
        assert!(!route.group_label().is_empty());
        assert!(!route.description().is_empty());
    }

    let (rt, _backend, mut state) = new_test_state(Some(AccountRef { mid: 1000, epoch: 1 }));
    assert_eq!(state.route(), Route::Home);
    assert!(!state.history.can_go_back());

    // Jump candidates -> detections(mid) -> debug(rpid) -> logs(actions)
    state.navigate_simple(Route::Candidates);
    assert_eq!(state.route(), Route::Candidates);

    state.navigate(RouteTarget::detections_for_mid(8888));
    assert_eq!(state.route(), Route::Detections);
    assert_eq!(state.list.detection_mid, Some(8888));

    state.navigate(RouteTarget::debug_comment(99999));
    assert_eq!(state.route(), Route::Debug);
    assert_eq!(state.debug.stored_id_input, "99999");

    state.navigate(RouteTarget::logs_actions());
    assert_eq!(state.route(), Route::Logs);
    assert!(state.list.logs_show_actions);

    // Back & forward navigation restores parameters
    state.go_back();
    assert_eq!(state.route(), Route::Debug);
    state.go_back();
    assert_eq!(state.route(), Route::Detections);
    assert_eq!(state.list.detection_mid, Some(8888));
    state.go_forward();
    assert_eq!(state.route(), Route::Debug);

    rt.block_on(async { tokio::task::yield_now().await });
    state.drain_messages();
}

#[test]
fn route_seq_discards_stale_list_responses() {
    let (_rt, _backend, mut state) = new_test_state(Some(AccountRef { mid: 1000, epoch: 1 }));
    state.navigate_simple(Route::Candidates);
    let old_seq = state.route_seq;

    // Navigate again so route_seq advances
    state.navigate_simple(Route::Blacklist);
    let new_seq = state.route_seq;
    assert!(new_seq > old_seq);

    // Deliver a stale response carrying old_seq
    state.handle_message(UiMessage::ListLoaded {
        seq: old_seq,
        route: Route::Blacklist,
        owner: Some(AccountRef { mid: 1000, epoch: 1 }),
        result: Ok(Page {
            items: vec![ListRow::Black(BlackRow {
                mid: 777,
                name: "stale".to_string(),
                face: String::new(),
                since: None,
                retained: false,
                video: None,
                body: None,
                reason: None,
                rpid: None,
            })],
            total: 1,
            index: 0,
        }),
    });
    assert!(state.list.rows.is_empty(), "stale response must be ignored");

    // Deliver current response carrying new_seq
    state.handle_message(UiMessage::ListLoaded {
        seq: new_seq,
        route: Route::Blacklist,
        owner: Some(AccountRef { mid: 1000, epoch: 1 }),
        result: Ok(Page {
            items: vec![ListRow::Black(BlackRow {
                mid: 888,
                name: "fresh".to_string(),
                face: String::new(),
                since: None,
                retained: false,
                video: None,
                body: None,
                reason: None,
                rpid: None,
            })],
            total: 1,
            index: 0,
        }),
    });
    assert_eq!(state.list.rows.len(), 1);
}

#[test]
fn account_change_clears_selection_and_binds_account_ref() {
    let acc1 = AccountRef { mid: 1000, epoch: 1 };
    let acc2 = AccountRef { mid: 1000, epoch: 2 };
    let (_rt, _backend, mut state) = new_test_state(Some(acc1));

    state.navigate_simple(Route::Candidates);
    state.list.selected_mids.insert(11);
    state.list.selected_mids.insert(22);

    // Prompting confirm binds acc1
    state.prompt_relation_confirm(RelationshipOp::Block, vec![11, 22]);
    assert!(matches!(
        state.modal.confirm,
        Some(ConfirmAction::ApplyRelation { owner, .. }) if owner == acc1
    ));

    // Epoch change clears selected_mids
    let next_dash = Arc::new(sample_dashboard(Some(acc2)));
    state.handle_message(UiMessage::DashboardSnapshot(next_dash));
    assert!(state.list.selected_mids.is_empty());
    assert_eq!(state.current_account(), Some(acc2));
}

#[test]
fn batch_relation_progress_cancellation_and_reconciliation() {
    let acc = AccountRef { mid: 1000, epoch: 1 };
    let (_rt, _backend, mut state) = new_test_state(Some(acc));

    state.list.selected_mids.insert(101);
    state.list.selected_mids.insert(102);
    state.list.selected_mids.insert(103);

    let batch_id = next_batch_id();
    let cancel = Cancel::new();
    state
        .batch
        .start(batch_id, RelationshipOp::Block, 3, cancel.clone());
    assert!(state.batch.is_running());

    // Incremental progress for mid 101
    state.handle_message(UiMessage::BackendEvent(EventEnvelope {
        sequence: 1,
        at: 1_700_000_000,
        event: BackendEvent::BatchRelationProgress(BatchProgressEvent {
            batch_id,
            done: 1,
            total: 3,
            latest: ActionResult {
                mid: 101,
                status: ActionStatus::Verified,
                detail: "已拉黑".to_string(),
            },
            stop: None,
            finished: false,
            error: None,
        }),
    }));
    assert!(!state.list.selected_mids.contains(&101));
    assert!(state.list.selected_mids.contains(&102));
    assert_eq!(state.batch.results.len(), 1);

    // User clicks "停止后续操作"
    assert!(state.batch.request_stop());
    assert!(cancel.is_cancelled());

    // Authoritative completion with PlatformLimit / Cancelled stop
    state.handle_message(UiMessage::BatchCompleted {
        result: Ok(BatchResult {
            batch_id,
            results: vec![
                ActionResult {
                    mid: 101,
                    status: ActionStatus::Verified,
                    detail: "已拉黑".to_string(),
                },
                ActionResult {
                    mid: 102,
                    status: ActionStatus::Verified,
                    detail: "已拉黑".to_string(),
                },
            ],
            stop: Some(BatchStop::Cancelled),
            remaining: vec![103],
        }),
    });

    assert!(!state.batch.is_running());
    assert!(!state.list.selected_mids.contains(&102));
    assert!(state.list.selected_mids.contains(&103));
    assert_eq!(state.batch.last_stop, Some(BatchStop::Cancelled));
    assert!(state.notice.as_deref().unwrap_or("").contains("已处理 2 个账号"));
}

#[test]
fn all_six_confirm_modals_dispatch_correctly() {
    let acc = AccountRef { mid: 1000, epoch: 1 };
    let (rt, backend, mut state) = new_test_state(Some(acc));

    let actions = vec![
        ConfirmAction::ApplyRelation {
            owner: acc,
            op: RelationshipOp::Block,
            mids: vec![11],
            protect_after_unblock: true,
        },
        ConfirmAction::CleanScanQueue,
        ConfirmAction::RemoveScanTask {
            id: 42,
            title: "视频A".to_string(),
        },
        ConfirmAction::BatchRemoveUnblockProtections {
            owner: acc,
            mids: vec![11, 12],
        },
        ConfirmAction::RemoveSingleProtection {
            owner: acc,
            mid: 13,
            kind: ProtectionKind::Unfollow,
        },
        ConfirmAction::StopService,
    ];

    for action in actions {
        assert!(!action.title().is_empty());
        assert!(!action.message().is_empty());
        state.execute_confirmed_action(action);
    }

    rt.block_on(async {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    });
    state.drain_messages();

    let rec = backend.recorder.lock().unwrap();
    assert!(rec.calls.iter().any(|c| c == "relationships"));
    assert!(rec.calls.iter().any(|c| c == "bulk_scans:Clean"));
    assert!(rec.calls.iter().any(|c| c == "update_scan:42:Remove"));
    assert!(
        rec.calls
            .iter()
            .any(|c| c == "remove_unblock_protections:2:true")
    );
    assert!(
        rec.calls
            .iter()
            .any(|c| c.starts_with("set_protection:13:Remove(Unfollow)"))
    );
    assert!(rec.shutdown_requested);
    drop(rec);

    // Shutdown overlay closes window when Lifecycle::Stopped arrives
    assert!(state.modal.shutdown.active);
    assert!(!state.should_close_window);
    backend.push_event(BackendEvent::Lifecycle(Lifecycle::Stopped));
    state.handle_message(UiMessage::BackendEvent(EventEnvelope {
        sequence: 2,
        at: 1_700_000_001,
        event: BackendEvent::Lifecycle(Lifecycle::Stopped),
    }));
    assert!(state.should_close_window);
}

#[test]
fn qr_avatar_icon_and_font_loading_are_robust() {
    // 1. QR from URL
    let challenge = QrChallenge {
        id: 1,
        url: "https://passport.bilibili.com/h5-app/passport/login/scan?qrcode_key=abc".to_string(),
        png: Vec::new(),
        expires: 0,
    };
    let img = qr_color_image(&challenge).expect("QR from URL should succeed");
    assert!(img.size[0] >= 120 && img.size[0] == img.size[1]);

    // 2. QR fallback PNG + circular avatar decode
    let mut png_bytes = Vec::new();
    let sample_rgba = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 111, 102, 255]));
    image::DynamicImage::ImageRgba8(sample_rgba)
        .write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .unwrap();

    let png_challenge = QrChallenge {
        id: 2,
        url: String::new(),
        png: png_bytes.clone(),
        expires: 0,
    };
    let fallback_img = qr_color_image(&png_challenge).expect("PNG fallback should succeed");
    assert_eq!(fallback_img.size, [32, 32]);

    let avatar = decode_circular_avatar(&png_bytes).expect("avatar decode should succeed");
    assert_eq!(avatar.size, [58, 58]);
    // Corner pixel must be transparent due to circular crop
    assert_eq!(avatar.pixels[0].a(), 0);
    // Center pixel must be opaque
    assert_eq!(avatar.pixels[29 * 58 + 29].a(), 255);

    // 3. Shield icon & default options
    let (rgba, w, h) = build_app_icon_rgba();
    assert_eq!((w, h), (32, 32));
    assert_eq!(rgba.len(), 32 * 32 * 4);
    let opts = default_native_options();
    assert!(opts.viewport.icon.is_some());

    // 4. Font loader fallback never panics even when paths do not exist
    let (defs, report) = build_font_definitions(&[r"C:\NonExistent\font.ttc"]);
    assert!(report.loaded_paths.is_empty());
    assert!(!defs.font_data.is_empty());
}

#[test]
fn formatting_helpers_match_original_semantics() {
    assert_eq!(format_unix(0), "—");
    assert_eq!(format_unix(1_700_000_000), "2023/11/15 06:13:20");
    assert_eq!(format_count(0), "0");
    assert_eq!(format_count(12_345_678), "12,345,678");
    assert_eq!(format_mib(1_048_576), "1.0 MiB");
    assert_eq!(
        video_url("BV1xx411c7mD"),
        "https://www.bilibili.com/video/BV1xx411c7mD"
    );
    assert_eq!(
        video_url("动态 123456"),
        "https://www.bilibili.com/opus/123456"
    );
    assert_eq!(
        comment_url("BV1xx411c7mD", 9876),
        "https://www.bilibili.com/video/BV1xx411c7mD?comment_on=9876"
    );

    let scan = ScanRow {
        id: 1,
        aid: 10,
        bvid_or_dynamic_label: "BV1xx411c7mD".to_string(),
        title: "t".to_string(),
        status: ScanStatus::Running,
        error: None,
        updated: 0,
        primary_done: false,
        origin: ScanOrigin::Manual,
        primary_count: 40,
        secondary_count: 10,
        threads_done: 2,
        threads: 5,
        missing_replies: 0,
        expected: 100,
    };
    assert_eq!(coverage_label(&scan), "50%");
}
