//! Central UI state machine, async message protocol, and anti-race dispatchers.

pub mod batch_state;
pub mod list_state;
pub mod modal_state;
pub mod route;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use biliguard_contract::*;
use tokio::sync::mpsc;

pub use batch_state::BatchState;
pub use list_state::*;
pub use modal_state::{ConfirmAction, ModalState, ShutdownOverlay};
pub use route::{NAV_GROUPS, NavHistory, Route, RouteTarget};

use crate::format::{
    annotation_label_text, batch_stop_label, export_format_ext, relationship_op_label,
};

/// All asynchronous completions and backend push events processed on the UI thread.
#[derive(Debug)]
pub enum UiMessage {
    DashboardSnapshot(Arc<Dashboard>),
    ActiveScansSnapshot(Arc<Vec<ScanRow>>),
    BackendEvent(EventEnvelope),
    EventsLagged(u64),

    // Command completions
    VideosLoaded {
        seq: u64,
        source: VideoSource,
        query: String,
        uploader: String,
        page: u32,
        result: Result<VideoPage>,
    },
    DynamicsLoaded {
        seq: u64,
        uploader: String,
        page: u32,
        result: Result<DynamicPage>,
    },
    TrackingLoaded {
        seq: u64,
        result: Result<TrackingState>,
        notice: Option<String>,
    },
    CompletedScansLoaded {
        seq: u64,
        result: Result<Page<ScanRow>>,
    },
    ListLoaded {
        seq: u64,
        route: Route,
        owner: Option<AccountRef>,
        result: Result<Page<ListRow>>,
    },
    ReasonsLoaded {
        seq: u64,
        mid: Option<Mid>,
        legacy: bool,
        result: Result<Vec<ReasonCount>>,
    },
    ProtectionNamesLoaded {
        seq: u64,
        owner: AccountRef,
        result: Result<BTreeMap<Mid, String>>,
    },
    SelectionLoaded {
        seq: u64,
        route: Route,
        owner: AccountRef,
        result: Result<Vec<Mid>>,
    },
    ImportSelectionLoaded {
        route: Route,
        owner: AccountRef,
        result: Result<Vec<Mid>>,
    },
    BatchCompleted {
        result: Result<BatchResult>,
    },
    EngineLoaded {
        seq: u64,
        result: Result<EngineSettings>,
        notice: Option<String>,
    },
    RecheckLoaded {
        seq: u64,
        result: Result<Option<RecheckView>>,
        notice: Option<String>,
    },
    StoredCommentLoaded {
        seq: u64,
        result: Result<DetectionSample>,
    },
    DebugCompleted {
        result: Result<Vec<DebugResult>>,
    },
    Annotated {
        index: usize,
        label: Label,
        result: Result<()>,
    },
    LocalModelConfigLoaded {
        result: Result<LocalModelConfig>,
    },
    LocalModelsLoaded {
        show_error: bool,
        result: Result<Vec<String>>,
    },
    ModelCheckCompleted {
        result: Result<ModelResult>,
    },
    QrChallengeReady {
        result: Result<QrChallenge>,
    },
    QrPollResult {
        challenge_id: ChallengeId,
        result: Result<LoginStatus>,
    },
    BackupsLoaded {
        seq: u64,
        result: Result<Vec<BackupInfo>>,
        notice: Option<String>,
    },
    ExportFinished {
        result: Result<ExportSummary>,
    },
    BackupExportFinished {
        dest_path: PathBuf,
        result: Result<()>,
    },
    ActionFinished {
        notice: Option<String>,
        reload_current: bool,
        refresh_dashboard: bool,
        navigate_to: Option<RouteTarget>,
        result: Result<()>,
    },
}

pub type RepaintCallback = Arc<dyn Fn() + Send + Sync>;

pub struct AppState {
    pub handle: Handle,
    pub runtime: tokio::runtime::Handle,
    pub tx: mpsc::UnboundedSender<UiMessage>,
    pub rx: mpsc::UnboundedReceiver<UiMessage>,
    pub repaint: RepaintCallback,

    pub history: NavHistory,
    pub route_seq: u64,
    pub busy_count: usize,

    pub dashboard: Option<Arc<Dashboard>>,
    pub active_scans: Arc<Vec<ScanRow>>,
    pub last_account: Option<AccountRef>,

    pub notice: Option<String>,
    pub notice_folder: Option<PathBuf>,
    pub error: Option<String>,

    pub videos: VideosViewState,
    pub scans: ScansViewState,
    pub list: ListViewState,
    pub batch: BatchState,
    pub rules: RulesViewState,
    pub debug: DebugViewState,
    pub login: LoginViewState,
    pub settings: SettingsViewState,
    pub modal: ModalState,

    pub should_close_window: bool,
    pub minimized_to_tray: bool,
    subscriptions_started: bool,
}

impl AppState {
    pub fn new(
        handle: Handle,
        runtime: tokio::runtime::Handle,
        repaint: RepaintCallback,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let initial_dash = handle.subscribe_dashboard().borrow().clone();
        let initial_scans = handle.subscribe_scans().borrow().clone();
        let initial_account = initial_dash.account.current;
        let mut settings = SettingsViewState::default();
        settings.apply_from_settings(&initial_dash.settings);

        Self {
            handle,
            runtime,
            tx,
            rx,
            repaint,
            history: NavHistory::default(),
            route_seq: 0,
            busy_count: 0,
            dashboard: Some(initial_dash),
            active_scans: initial_scans,
            last_account: initial_account,
            notice: None,
            notice_folder: None,
            error: None,
            videos: VideosViewState::default(),
            scans: ScansViewState::default(),
            list: ListViewState::default(),
            batch: BatchState::default(),
            rules: RulesViewState::default(),
            debug: DebugViewState::default(),
            login: LoginViewState::default(),
            settings,
            modal: ModalState::default(),
            should_close_window: false,
            minimized_to_tray: false,
            subscriptions_started: false,
        }
    }

    pub fn route(&self) -> Route {
        self.history.current().route
    }

    pub fn is_busy(&self) -> bool {
        self.busy_count > 0
    }

    pub fn current_account(&self) -> Option<AccountRef> {
        self.dashboard.as_ref().and_then(|d| d.account.current)
    }

    pub fn is_logged_in(&self) -> bool {
        self.dashboard
            .as_ref()
            .is_some_and(|d| d.account.logged && !d.account.expired && d.account.current.is_some())
    }

    pub fn is_follow_complete(&self) -> bool {
        self.dashboard.as_ref().is_some_and(|d| d.follow.complete)
    }

    pub fn has_active_background_work(&self) -> bool {
        let has_scans = self.active_scans.iter().any(|s| {
            matches!(s.status, ScanStatus::Queued | ScanStatus::Running)
        });
        let recheck_running = self
            .rules
            .recheck
            .as_ref()
            .is_some_and(|r| r.run.status == RecheckStatus::Running);
        has_scans || recheck_running || self.batch.is_running()
    }

    /// Starts watch & broadcast subscriptions so backend changes immediately wake the UI.
    pub fn start_subscriptions(&mut self) {
        if self.subscriptions_started {
            return;
        }
        self.subscriptions_started = true;

        // 1. Dashboard watch
        {
            let mut rx = self.handle.subscribe_dashboard();
            let tx = self.tx.clone();
            let repaint = self.repaint.clone();
            self.runtime.spawn(async move {
                let current = rx.borrow_and_update().clone();
                let _ = tx.send(UiMessage::DashboardSnapshot(current));
                repaint();
                while rx.changed().await.is_ok() {
                    let next = rx.borrow_and_update().clone();
                    if tx.send(UiMessage::DashboardSnapshot(next)).is_err() {
                        break;
                    }
                    repaint();
                }
            });
        }

        // 2. Active scans watch
        {
            let mut rx = self.handle.subscribe_scans();
            let tx = self.tx.clone();
            let repaint = self.repaint.clone();
            self.runtime.spawn(async move {
                let current = rx.borrow_and_update().clone();
                let _ = tx.send(UiMessage::ActiveScansSnapshot(current));
                repaint();
                while rx.changed().await.is_ok() {
                    let next = rx.borrow_and_update().clone();
                    if tx.send(UiMessage::ActiveScansSnapshot(next)).is_err() {
                        break;
                    }
                    repaint();
                }
            });
        }

        // 3. Backend broadcast events
        {
            let mut rx = self.handle.subscribe_events();
            let tx = self.tx.clone();
            let repaint = self.repaint.clone();
            self.runtime.spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(env) => {
                            if tx.send(UiMessage::BackendEvent(env)).is_err() {
                                break;
                            }
                            repaint();
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            if tx.send(UiMessage::EventsLagged(skipped)).is_err() {
                                break;
                            }
                            repaint();
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
        }

        self.refresh_dashboard();
    }

    pub fn send_msg(&self, msg: UiMessage) {
        let _ = self.tx.send(msg);
        (self.repaint)();
    }

    pub fn clear_banners(&mut self) {
        self.error = None;
        self.notice = None;
        self.notice_folder = None;
    }

    pub fn set_notice(&mut self, text: impl Into<String>) {
        self.error = None;
        self.notice = Some(text.into());
        self.notice_folder = None;
    }

    pub fn set_error(&mut self, text: impl Into<String>) {
        self.notice = None;
        self.notice_folder = None;
        self.error = Some(text.into());
    }

    pub fn navigate(&mut self, target: RouteTarget) {
        self.history.push(target.clone());
        self.apply_route_target(target);
    }

    pub fn navigate_simple(&mut self, route: Route) {
        self.navigate(RouteTarget::simple(route));
    }

    pub fn go_back(&mut self) {
        if let Some(target) = self.history.go_back() {
            self.apply_route_target(target);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(target) = self.history.go_forward() {
            self.apply_route_target(target);
        }
    }

    fn apply_route_target(&mut self, target: RouteTarget) {
        // Leaving login stops active QR polling to prevent stray network calls.
        if self.login.poll_cancel.is_some() && target.route != Route::Login {
            self.cancel_active_qr_login();
        }

        self.route_seq = self.route_seq.wrapping_add(1);
        self.clear_banners();
        if !self.batch.is_running() {
            self.batch.results.clear();
            self.batch.last_stop = None;
        }

        self.list.reset_for_navigation();
        self.list.detection_mid = target.detection_mid;
        self.list.logs_show_actions = target.logs_actions;
        self.scans.show_completed = target.scans_completed;

        match target.route {
            Route::Home => {
                self.refresh_dashboard();
            }
            Route::Videos => {
                if self.videos.items.is_empty() {
                    self.search_videos(String::new(), 1, String::new());
                }
            }
            Route::Scans => {
                if self.scans.show_completed {
                    self.load_completed_scans();
                } else {
                    self.load_tracking();
                }
            }
            Route::Detections => {
                self.load_detection_reasons();
                self.load_current_list();
            }
            Route::Candidates
            | Route::Blacklist
            | Route::Follow
            | Route::ManualWhitelist
            | Route::Protection
            | Route::Logs => {
                self.load_current_list();
            }
            Route::Rules => {
                self.load_engine();
                self.load_recheck(0);
            }
            Route::Debug => {
                self.load_local_model_config();
                if let Some(rpid) = target.debug_rpid {
                    self.debug.stored_id_input = rpid.to_string();
                    self.load_stored_comment(rpid);
                }
            }
            Route::Login => {
                self.refresh_dashboard();
            }
            Route::Settings => {
                self.refresh_dashboard();
                self.load_backups();
            }
        }
    }

    /// Processes all queued messages from background tasks and backend events.
    pub fn drain_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_message(msg);
        }
    }

    pub fn handle_message(&mut self, msg: UiMessage) {
        match msg {
            UiMessage::DashboardSnapshot(next) => self.on_dashboard_updated(next),
            UiMessage::ActiveScansSnapshot(next) => self.on_active_scans_updated(next),
            UiMessage::BackendEvent(env) => self.on_backend_event(env),
            UiMessage::EventsLagged(_) => {
                self.refresh_dashboard();
                self.reload_active_view();
            }

            UiMessage::VideosLoaded {
                seq,
                source,
                query,
                uploader,
                page,
                result,
            } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(vp) => {
                        self.videos.source = source;
                        self.videos.active_query = query;
                        self.videos.active_uploader = uploader;
                        self.videos.page = page;
                        self.videos.total_pages = vp.total_pages.max(1);
                        self.videos.items = vp.items;
                        self.videos.selected_aids.clear();
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::DynamicsLoaded {
                seq,
                uploader,
                page,
                result,
            } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(dp) => {
                        self.videos.source = VideoSource::Dynamic;
                        self.videos.active_uploader = uploader;
                        self.videos.page = page;
                        if page == 1 {
                            self.videos.dynamic_cursors = vec![None];
                        }
                        let idx = page as usize;
                        if self.videos.dynamic_cursors.len() <= idx {
                            self.videos.dynamic_cursors.resize(idx + 1, None);
                        }
                        self.videos.dynamic_cursors[idx] = dp.next.clone();
                        self.videos.next_dynamic = dp.next;
                        self.videos.items = dp.items;
                        self.videos.selected_aids.clear();
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::TrackingLoaded {
                seq,
                result,
                notice,
            } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(state) => {
                        self.scans.tracked_uploader_input =
                            state.uploader.map(|m| m.to_string()).unwrap_or_default();
                        self.scans.track_mode = state.mode.clone().unwrap_or(TrackingMode::Both);
                        self.scans.tracking = Some(state);
                        if let Some(n) = notice {
                            self.set_notice(n);
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::CompletedScansLoaded { seq, result } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(page) => {
                        self.scans.completed_total = page.total;
                        let last_page =
                            ((page.total.saturating_add(49)) / 50).saturating_sub(1) as u32;
                        if page.items.is_empty() && self.scans.completed_page > last_page {
                            self.scans.completed_page = last_page;
                            self.scans.completed_page_entry = (last_page + 1).to_string();
                            self.load_completed_scans();
                        } else {
                            self.scans.completed_rows = page.items;
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::ListLoaded {
                seq,
                route,
                owner,
                result,
            } => {
                self.end_busy();
                if seq != self.route_seq || route != self.route() {
                    return;
                }
                match result {
                    Ok(page) => {
                        self.list.total = page.total;
                        let last_page =
                            ((page.total.saturating_add(49)) / 50).saturating_sub(1) as u32;
                        if page.items.is_empty() && self.list.page > last_page {
                            self.list.page = last_page;
                            self.list.page_entry = (last_page + 1).to_string();
                            self.load_current_list();
                            return;
                        }
                        self.list.rows = page.items;
                        if matches!(route, Route::Protection | Route::ManualWhitelist)
                            && let Some(owner_ref) = owner
                        {
                            self.fetch_missing_protection_names(owner_ref, route);
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::ReasonsLoaded {
                seq,
                mid,
                legacy,
                result,
            } => {
                if seq != self.route_seq
                    || self.route() != Route::Detections
                    || self.list.detection_mid != mid
                    || self.list.detection_legacy != legacy
                {
                    return;
                }
                match result {
                    Ok(reasons) => self.list.reason_options = reasons,
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::ProtectionNamesLoaded { seq, owner, result } => {
                if seq != self.route_seq || self.current_account() != Some(owner) {
                    return;
                }
                match result {
                    Ok(names) => {
                        for row in &mut self.list.rows {
                            match row {
                                ListRow::Protection(r) if r.name.trim().is_empty() => {
                                    if let Some(name) = names.get(&r.mid) {
                                        r.name = name.clone();
                                    }
                                }
                                ListRow::Manual(r) if r.name.trim().is_empty() => {
                                    if let Some(name) = names.get(&r.mid) {
                                        r.name = name.clone();
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::SelectionLoaded {
                seq,
                route,
                owner,
                result,
            } => {
                self.end_busy();
                if seq != self.route_seq
                    || route != self.route()
                    || self.current_account() != Some(owner)
                {
                    return;
                }
                match result {
                    Ok(ids) => {
                        let count = ids.len();
                        self.list.selected_mids = ids.into_iter().collect();
                        self.set_notice(format!("已选中 {count} 个可操作账号。"));
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::ImportSelectionLoaded {
                route,
                owner,
                result,
            } => {
                self.end_busy();
                if route != self.route() || self.current_account() != Some(owner) {
                    return;
                }
                match result {
                    Ok(ids) => {
                        self.list.import_text.clear();
                        let count = ids.len();
                        if route == Route::Blacklist {
                            if !ids.is_empty() {
                                self.modal.confirm = Some(ConfirmAction::ApplyRelation {
                                    owner,
                                    op: RelationshipOp::Block,
                                    mids: ids,
                                    protect_after_unblock: self.list.protect_after_unblock,
                                });
                            }
                        } else {
                            self.list.selected_mids = ids.into_iter().collect();
                        }
                        self.set_notice(format!("从名单中匹配到 {count} 个可操作账号。"));
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::BatchCompleted { result } => {
                self.end_busy();
                match result {
                    Ok(batch_res) => {
                        let stop = batch_res.stop;
                        let processed = batch_res.results.len();
                        let remaining = batch_res.remaining.len();
                        self.batch.finish(batch_res, &mut self.list.selected_mids);
                        if let Some(reason) = stop {
                            self.set_notice(format!(
                                "已处理 {processed} 个账号，剩余 {remaining} 个未执行（{}）。",
                                batch_stop_label(reason)
                            ));
                        } else {
                            self.set_notice(format!("已完成 {processed} 个账号的关系核验与操作。"));
                        }
                        self.refresh_dashboard();
                        self.reload_active_view();
                    }
                    Err(err) => {
                        self.batch.active = None;
                        self.set_error(format!(
                            "{}。已停止后续操作，请在日志中核对当前账号。",
                            err.message
                        ));
                        self.refresh_dashboard();
                        self.reload_active_view();
                    }
                }
            }
            UiMessage::EngineLoaded {
                seq,
                result,
                notice,
            } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(engine) => {
                        self.rules.draft_config = Some(engine.config.clone());
                        self.rules.engine = Some(engine);
                        if let Some(n) = notice {
                            self.set_notice(n);
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::RecheckLoaded {
                seq,
                result,
                notice,
            } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(view) => {
                        self.rules.recheck = view;
                        if let Some(n) = notice {
                            self.set_notice(n);
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::StoredCommentLoaded { seq, result } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(sample) => {
                        self.debug.mode = DebugMode::Single;
                        self.debug.sample_text = sample.text.clone();
                        self.debug.sample_mid =
                            sample.mid.map(|m| m.to_string()).unwrap_or_default();
                        self.debug.sample_video = sample.video.clone().unwrap_or_default();
                        self.debug.sample_nickname = sample.nickname.clone().unwrap_or_default();
                        self.debug.sample_signature = sample.signature.clone().unwrap_or_default();
                        self.debug.sample_level =
                            sample.level.map(|l| l.to_string()).unwrap_or_default();
                        self.debug.sample_is_reply = sample.is_reply;
                        self.debug.sample_loaded = Some(sample.clone());
                        self.run_debug_input(DebugInput::Sample(sample));
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::DebugCompleted { result } => {
                self.end_busy();
                match result {
                    Ok(results) => {
                        let count = results.len();
                        self.debug.annotations.clear();
                        self.debug.results = results;
                        self.set_notice(format!("完成 {count} 条规则测试。"));
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::Annotated {
                index,
                label,
                result,
            } => {
                self.end_busy();
                match result {
                    Ok(()) => {
                        self.debug
                            .annotations
                            .insert(index, annotation_label_text(&label).to_string());
                        self.set_notice("标注已存入本地样本库。");
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::LocalModelConfigLoaded { result } => match result {
                Ok(cfg) => {
                    self.debug.provider = cfg.endpoint.provider;
                    if !cfg.endpoint.address.is_empty() {
                        self.debug.address = cfg.endpoint.address;
                    }
                    self.debug.model = cfg.model;
                    self.refresh_local_models(false);
                }
                Err(_) => {
                    self.refresh_local_models(false);
                }
            },
            UiMessage::LocalModelsLoaded { show_error, result } => {
                self.debug.model_loading = false;
                match result {
                    Ok(models) => {
                        self.debug.model_error = None;
                        if !models.is_empty() && !models.contains(&self.debug.model) {
                            self.debug.model = models[0].clone();
                        }
                        self.debug.models = models;
                        self.persist_local_model_config();
                    }
                    Err(err) => {
                        if show_error {
                            self.debug.model_error = Some(err.message);
                        }
                    }
                }
            }
            UiMessage::ModelCheckCompleted { result } => {
                self.end_busy();
                match result {
                    Ok(verdict) => {
                        self.debug.model_error = None;
                        self.debug.model_result = Some(verdict);
                        self.persist_local_model_config();
                    }
                    Err(err) => {
                        self.debug.model_error = Some(err.message);
                    }
                }
            }
            UiMessage::QrChallengeReady { result } => {
                self.end_busy();
                match result {
                    Ok(challenge) => {
                        let challenge_id = challenge.id;
                        self.login.challenge = Some(challenge);
                        self.login.status = Some(LoginStatus::Waiting);
                        self.login.qr_dirty = true;
                        self.start_qr_polling(challenge_id);
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::QrPollResult {
                challenge_id,
                result,
            } => {
                if self.login.challenge.as_ref().map(|c| c.id) != Some(challenge_id) {
                    return;
                }
                match result {
                    Ok(status) => {
                        let terminal =
                            matches!(status, LoginStatus::Logged(_) | LoginStatus::Expired);
                        self.login.status = Some(status);
                        if terminal {
                            self.login.challenge = None;
                            self.login.qr_dirty = true;
                            if let Some(cancel) = self.login.poll_cancel.take() {
                                cancel.cancel();
                            }
                            self.refresh_dashboard();
                        }
                    }
                    Err(err) => {
                        if let Some(cancel) = self.login.poll_cancel.take() {
                            cancel.cancel();
                        }
                        if err.kind != ErrorKind::Cancelled {
                            self.set_error(err.message);
                        }
                    }
                }
            }
            UiMessage::BackupsLoaded {
                seq,
                result,
                notice,
            } => {
                self.end_busy();
                if seq != self.route_seq {
                    return;
                }
                match result {
                    Ok(files) => {
                        self.settings.backups = files;
                        if let Some(n) = notice {
                            self.set_notice(n);
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::ExportFinished { result } => {
                self.end_busy();
                match result {
                    Ok(summary) => {
                        self.error = None;
                        self.notice = Some(format!(
                            "已导出 {} 条记录至 {}",
                            summary.rows,
                            summary.path.display()
                        ));
                        self.notice_folder = summary.path.parent().map(|p| p.to_path_buf());
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::BackupExportFinished { dest_path, result } => {
                self.end_busy();
                match result {
                    Ok(()) => {
                        self.error = None;
                        self.notice = Some(format!("备份已保存至 {}", dest_path.display()));
                        self.notice_folder = dest_path.parent().map(|p| p.to_path_buf());
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
            UiMessage::ActionFinished {
                notice,
                reload_current,
                refresh_dashboard,
                navigate_to,
                result,
            } => {
                self.end_busy();
                match result {
                    Ok(()) => {
                        if let Some(target) = navigate_to {
                            self.navigate(target);
                        } else if reload_current {
                            self.reload_active_view();
                        }
                        if refresh_dashboard {
                            self.refresh_dashboard();
                        }
                        if let Some(n) = notice {
                            self.set_notice(n);
                        }
                    }
                    Err(err) => self.set_error(err.message),
                }
            }
        }
    }

    fn on_dashboard_updated(&mut self, next: Arc<Dashboard>) {
        let prev = self.dashboard.clone();
        let account_changed = self.last_account != next.account.current;
        self.last_account = next.account.current;

        if account_changed {
            self.list.selected_mids.clear();
            self.settings.apply_from_settings(&next.settings);
        } else if !self.settings.loaded || self.route() != Route::Settings {
            self.settings.apply_from_settings(&next.settings);
        }

        self.dashboard = Some(next.clone());

        if let Some(previous) = prev {
            let blacklist_updated = previous.blocked != next.blocked
                || previous.black_synced != next.black_synced
                || account_changed;

            if account_changed && self.route() == Route::Protection {
                self.list.page = 0;
                self.list.page_entry = "1".to_string();
                self.load_current_list();
            } else if self.route() == Route::Detections
                && (blacklist_updated || previous.action_failures != next.action_failures)
            {
                self.load_current_list();
            } else if self.route() == Route::Candidates
                && !self.is_busy()
                && (blacklist_updated || previous.candidates != next.candidates)
            {
                self.load_current_list();
            }
        }
    }

    fn on_active_scans_updated(&mut self, next: Arc<Vec<ScanRow>>) {
        if self.route() == Route::Scans
            && self.scans.show_completed
            && self.scans.completed_page == 0
            && !self.is_busy()
        {
            let active_ids: BTreeSet<TaskId> = next.iter().map(|t| t.id).collect();
            if self.active_scans.iter().any(|t| !active_ids.contains(&t.id)) {
                self.load_completed_scans();
            }
        }
        self.active_scans = next;
    }

    fn on_backend_event(&mut self, env: EventEnvelope) {
        match env.event {
            BackendEvent::Lifecycle(Lifecycle::Stopping) => {
                self.modal.shutdown.active = true;
                if self.modal.shutdown.stage.is_empty() {
                    self.modal.shutdown.stage = "正在保存扫描断点并关闭数据库…".to_string();
                }
            }
            BackendEvent::Lifecycle(Lifecycle::Stopped) => {
                self.modal.shutdown.done = true;
                self.should_close_window = true;
            }
            BackendEvent::ShutdownProgress { stage, done } => {
                self.modal.shutdown.active = true;
                self.modal.shutdown.stage = stage;
                self.modal.shutdown.done = done;
                if done {
                    self.should_close_window = true;
                }
            }
            BackendEvent::RecheckProgress(view) => {
                self.rules.recheck = view;
            }
            BackendEvent::BatchRelationProgress(progress) => {
                if let Some(mid) = self.batch.apply_progress(&progress) {
                    self.list.selected_mids.remove(&mid);
                }
            }
            BackendEvent::BatchRelationFinished(result) => {
                self.batch.finish(result, &mut self.list.selected_mids);
            }
            BackendEvent::QrLoginStateChanged(qr_event) => match qr_event {
                QrLoginEvent::Ready(challenge) => {
                    self.login.challenge = Some(challenge);
                    self.login.status = Some(LoginStatus::Waiting);
                    self.login.qr_dirty = true;
                }
                QrLoginEvent::Status { id, status } => {
                    if self.login.challenge.as_ref().map(|c| c.id) == Some(id) {
                        let terminal =
                            matches!(status, LoginStatus::Logged(_) | LoginStatus::Expired);
                        self.login.status = Some(status);
                        if terminal {
                            self.login.challenge = None;
                            self.login.qr_dirty = true;
                            if let Some(c) = self.login.poll_cancel.take() {
                                c.cancel();
                            }
                            self.refresh_dashboard();
                        }
                    }
                }
                QrLoginEvent::Failed { id, error } => {
                    if self.login.challenge.as_ref().map(|c| c.id) == Some(id) {
                        if let Some(c) = self.login.poll_cancel.take() {
                            c.cancel();
                        }
                        self.set_error(error.message);
                    }
                }
            },
            BackendEvent::TrackingChanged(state) => {
                self.scans.tracking = Some(state);
            }
            BackendEvent::BackupCreated(info) => {
                if !self.settings.backups.iter().any(|b| b.name == info.name) {
                    self.settings.backups.insert(0, info);
                }
            }
            BackendEvent::Changed(scope) => match scope {
                ChangeScope::Rules if self.route() == Route::Rules => {
                    self.load_engine();
                }
                ChangeScope::Backups if self.route() == Route::Settings => {
                    self.load_backups();
                }
                ChangeScope::Logs | ChangeScope::Actions if self.route() == Route::Logs => {
                    self.load_current_list();
                }
                ChangeScope::Lists | ChangeScope::Protection | ChangeScope::Detections
                    if self.route().is_list_route() && !self.is_busy() =>
                {
                    self.load_current_list();
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn begin_busy(&mut self) {
        self.busy_count = self.busy_count.saturating_add(1);
    }

    fn end_busy(&mut self) {
        self.busy_count = self.busy_count.saturating_sub(1);
    }

    pub fn reload_active_view(&mut self) {
        match self.route() {
            Route::Home => self.refresh_dashboard(),
            Route::Videos => {}
            Route::Scans => {
                if self.scans.show_completed {
                    self.load_completed_scans();
                } else {
                    self.load_tracking();
                }
            }
            Route::Rules => {
                self.load_engine();
                let offset = self.rules.recheck.as_ref().map(|r| r.offset).unwrap_or(0);
                self.load_recheck(offset);
            }
            Route::Settings => {
                self.refresh_dashboard();
                self.load_backups();
            }
            r if r.is_list_route() => self.load_current_list(),
            _ => {}
        }
    }

    // -------------------------------------------------------------------------
    // Backend command dispatchers
    // -------------------------------------------------------------------------

    pub fn refresh_dashboard(&self) {
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            if let Ok(dash) = handle.dashboard().await {
                let _ = tx.send(UiMessage::DashboardSnapshot(Arc::new(dash)));
                repaint();
            }
        });
    }

    pub fn search_videos(&mut self, query: String, page: u32, uploader: String) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let req = VideoSearch {
                query: query.clone(),
                page,
                uploader: if uploader.is_empty() {
                    None
                } else {
                    Some(uploader.clone())
                },
            };
            let result = handle.search_videos(req, Cancel::new()).await;
            let _ = tx.send(UiMessage::VideosLoaded {
                seq,
                source: VideoSource::Videos,
                query,
                uploader,
                page,
                result,
            });
            repaint();
        });
    }

    pub fn search_dynamics(&mut self, uploader: String, page: u32) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let cursor = if page <= 1 {
            None
        } else {
            self.videos
                .dynamic_cursors
                .get((page - 1) as usize)
                .cloned()
                .flatten()
        };
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle
                .search_dynamics(uploader.clone(), cursor, Cancel::new())
                .await;
            let _ = tx.send(UiMessage::DynamicsLoaded {
                seq,
                uploader,
                page,
                result,
            });
            repaint();
        });
    }

    pub fn enqueue_selected_videos(&mut self) {
        let targets: Vec<MediaTarget> = self
            .videos
            .items
            .iter()
            .filter(|v| self.videos.selected_aids.contains(&v.aid))
            .cloned()
            .collect();
        if targets.is_empty() {
            return;
        }
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.queue_scans(targets).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: Some("所选视频已加入扫描队列。".to_string()),
                reload_current: false,
                refresh_dashboard: true,
                navigate_to: Some(RouteTarget::simple(Route::Scans)),
                result,
            });
            repaint();
        });
    }

    pub fn set_scan_speed(&mut self, preset: SpeedPreset) {
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let res = handle.set_scan_speed(preset).await;
            let (notice, mapped) = match res {
                Ok(speed) => (Some(format!("扫描速度已切换为「{}」。", speed.label)), Ok(())),
                Err(e) => (None, Err(e)),
            };
            let _ = tx.send(UiMessage::ActionFinished {
                notice,
                reload_current: false,
                refresh_dashboard: true,
                navigate_to: None,
                result: mapped,
            });
            repaint();
        });
    }

    pub fn set_ranking(&mut self, enabled: bool, region: Option<u16>, notice: Option<String>) {
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.set_ranking(RankingChange { enabled, region }).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice,
                reload_current: false,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn load_tracking(&mut self) {
        self.begin_busy();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.tracking().await;
            let _ = tx.send(UiMessage::TrackingLoaded {
                seq,
                result,
                notice: None,
            });
            repaint();
        });
    }

    pub fn save_tracking(&mut self, change: TrackingChange) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let notice = match &change {
            TrackingChange::Off => Some("已停止追扫。".to_string()),
            TrackingChange::Track { .. } => Some("已保存 UP 主追扫设置。".to_string()),
        };
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.set_tracking(change).await;
            let _ = tx.send(UiMessage::TrackingLoaded {
                seq,
                result,
                notice,
            });
            repaint();
        });
    }

    pub fn load_completed_scans(&mut self) {
        self.begin_busy();
        let seq = self.route_seq;
        let page = self.scans.completed_page;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.completed_scans(page).await;
            let _ = tx.send(UiMessage::CompletedScansLoaded { seq, result });
            repaint();
        });
    }

    pub fn update_scan_task(&mut self, id: TaskId, op: ScanOp, switch_to_queue: bool) {
        self.begin_busy();
        self.clear_banners();
        let notice = match op {
            ScanOp::Rescan => Some("任务已重新入队。".to_string()),
            _ => None,
        };
        if switch_to_queue {
            self.scans.show_completed = false;
        }
        let reload_current = self.scans.show_completed;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.update_scan(id, op).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice,
                reload_current,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn bulk_scans(&mut self, op: BulkScanOp) {
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let res = handle.bulk_scans(op).await;
            let (notice, mapped) = match res {
                Ok(count) => (Some(format!("已更新 {count} 项任务。")), Ok(())),
                Err(e) => (None, Err(e)),
            };
            let _ = tx.send(UiMessage::ActionFinished {
                notice,
                reload_current: false,
                refresh_dashboard: true,
                navigate_to: None,
                result: mapped,
            });
            repaint();
        });
    }

    pub fn build_list_filter(&self, route: Route) -> Option<ListFilter> {
        let q = self.list.active_keyword.clone();
        match route {
            Route::Detections => Some(ListFilter::Detections(DetectionFilter {
                q,
                mid: self.list.detection_mid,
                legacy: self.list.detection_legacy,
                verdict: self.list.detection_verdict,
                block: self.list.detection_block.clone(),
                reasons: self.list.selected_reasons.clone(),
                sort_by_score: self.list.sort_by_score,
            })),
            Route::Candidates => Some(ListFilter::Candidates {
                q,
                reviewed: self.list.candidates_reviewed,
                sort_by_score: self.list.sort_by_score,
            }),
            Route::Blacklist => Some(ListFilter::Black {
                q,
                retained: self.list.black_retained_only,
                oldest_first: self.list.oldest_first,
            }),
            Route::Follow => Some(ListFilter::Follow { q }),
            Route::ManualWhitelist => Some(ListFilter::Manual { q }),
            Route::Protection => Some(ListFilter::Protection { q }),
            Route::Logs => {
                if self.list.logs_show_actions {
                    Some(ListFilter::Actions { q })
                } else {
                    Some(ListFilter::Logs { q })
                }
            }
            _ => None,
        }
    }

    pub fn build_export_query(&self, route: Route) -> Option<ExportQuery> {
        let q = self.list.active_keyword.clone();
        let filter = match route {
            Route::Detections => ExportFilter::Detections(DetectionFilter {
                q,
                mid: self.list.detection_mid,
                legacy: self.list.detection_legacy,
                verdict: self.list.detection_verdict,
                block: self.list.detection_block.clone(),
                reasons: self.list.selected_reasons.clone(),
                sort_by_score: self.list.sort_by_score,
            }),
            Route::Candidates => ExportFilter::Candidates {
                q,
                reviewed: self.list.candidates_reviewed,
                sort_by_score: self.list.sort_by_score,
            },
            Route::Blacklist => ExportFilter::Black {
                q,
                retained: self.list.black_retained_only,
                oldest_first: self.list.oldest_first,
            },
            Route::ManualWhitelist => ExportFilter::Manual { q },
            _ => return None,
        };
        Some(ExportQuery {
            owner: self.current_account(),
            filter,
        })
    }

    pub fn load_current_list(&mut self) {
        let route = self.route();
        let Some(filter) = self.build_list_filter(route) else {
            return;
        };
        self.begin_busy();
        let seq = self.route_seq;
        let owner = self.current_account();
        let page = self.list.page;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.list(ListQuery { owner, filter }, page).await;
            let _ = tx.send(UiMessage::ListLoaded {
                seq,
                route,
                owner,
                result,
            });
            repaint();
        });
    }

    pub fn load_detection_reasons(&self) {
        let seq = self.route_seq;
        let mid = self.list.detection_mid;
        let legacy = self.list.detection_legacy;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.detection_reasons(mid, legacy).await;
            let _ = tx.send(UiMessage::ReasonsLoaded {
                seq,
                mid,
                legacy,
                result,
            });
            repaint();
        });
    }

    fn fetch_missing_protection_names(&self, owner: AccountRef, route: Route) {
        let scope = match route {
            Route::ManualWhitelist => NameScope::Manual,
            Route::Protection => NameScope::Protection,
            _ => return,
        };
        let mut mids: Vec<Mid> = self
            .list
            .rows
            .iter()
            .filter_map(|row| match row {
                ListRow::Protection(r) if r.name.trim().is_empty() => Some(r.mid),
                ListRow::Manual(r) if r.name.trim().is_empty() => Some(r.mid),
                _ => None,
            })
            .collect();
        mids.sort_unstable();
        mids.dedup();
        if mids.is_empty() {
            return;
        }
        mids.truncate(50);
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle
                .protection_names(owner, mids, scope, Cancel::new())
                .await;
            let _ = tx.send(UiMessage::ProtectionNamesLoaded { seq, owner, result });
            repaint();
        });
    }

    pub fn select_all_eligible(&mut self) {
        let Some(owner) = self.current_account() else {
            self.set_error("请先登录 B 站账号。");
            return;
        };
        let route = self.route();
        let seq = self.route_seq;
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();

        match route {
            Route::Detections => {
                let filter = DetectionFilter {
                    q: self.list.active_keyword.clone(),
                    mid: self.list.detection_mid,
                    legacy: self.list.detection_legacy,
                    verdict: self.list.detection_verdict,
                    block: self.list.detection_block.clone(),
                    reasons: self.list.selected_reasons.clone(),
                    sort_by_score: self.list.sort_by_score,
                };
                self.runtime.spawn(async move {
                    let result = handle.select_detections(owner, filter).await;
                    let _ = tx.send(UiMessage::SelectionLoaded {
                        seq,
                        route,
                        owner,
                        result,
                    });
                    repaint();
                });
            }
            Route::Candidates | Route::Blacklist | Route::Protection => {
                let filter = match route {
                    Route::Candidates => SelectionFilter::Candidates {
                        q: self.list.active_keyword.clone(),
                    },
                    Route::Blacklist => SelectionFilter::Black {
                        q: self.list.active_keyword.clone(),
                        retained: self.list.black_retained_only,
                    },
                    Route::Protection => SelectionFilter::Protection {
                        q: self.list.active_keyword.clone(),
                    },
                    _ => unreachable!(),
                };
                self.runtime.spawn(async move {
                    let result = handle.select_accounts(owner, filter).await;
                    let _ = tx.send(UiMessage::SelectionLoaded {
                        seq,
                        route,
                        owner,
                        result,
                    });
                    repaint();
                });
            }
            _ => {
                self.end_busy();
            }
        }
    }

    pub fn import_selection(&mut self) {
        let Some(owner) = self.current_account() else {
            self.set_error("请先登录 B 站账号。");
            return;
        };
        let route = self.route();
        let view = match route {
            Route::Candidates => ImportView::Candidates,
            Route::Blacklist => ImportView::Black,
            Route::Detections => ImportView::Detections,
            _ => return,
        };
        let input = self.list.import_text.clone();
        if input.trim().is_empty() {
            return;
        }
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.import_selection(owner, view, input).await;
            let _ = tx.send(UiMessage::ImportSelectionLoaded {
                route,
                owner,
                result,
            });
            repaint();
        });
    }

    pub fn import_manual_whitelist(&mut self) {
        let Some(owner) = self.current_account() else {
            self.set_error("请先登录 B 站账号。");
            return;
        };
        let input = self.list.import_text.clone();
        let note = self.list.manual_note.clone();
        if input.trim().is_empty() {
            return;
        }
        self.list.import_text.clear();
        self.list.manual_note.clear();
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let res = handle.import_manual(owner, input, note).await;
            let (notice, mapped) = match res {
                Ok(added) => (Some(format!("新增 {added} 个白名单账号。")), Ok(())),
                Err(e) => (None, Err(e)),
            };
            let _ = tx.send(UiMessage::ActionFinished {
                notice,
                reload_current: true,
                refresh_dashboard: true,
                navigate_to: None,
                result: mapped,
            });
            repaint();
        });
    }

    pub fn sync_account_list(&mut self, kind: SyncKind) {
        let Some(owner) = self.current_account() else {
            self.set_error("请先登录 B 站账号。");
            return;
        };
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.sync(owner, kind, Cancel::new()).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: Some("同步完成。".to_string()),
                reload_current: true,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn execute_confirmed_action(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::ApplyRelation {
                owner,
                op,
                mids,
                protect_after_unblock,
            } => {
                let batch_id = next_batch_id();
                let cancel = Cancel::new();
                self.batch
                    .start(batch_id, op.clone(), mids.len() as Count, cancel.clone());
                self.begin_busy();
                self.clear_banners();
                let handle = self.handle.clone();
                let tx = self.tx.clone();
                let repaint = self.repaint.clone();
                self.runtime.spawn(async move {
                    let req = RelationshipRequest {
                        batch_id,
                        owner,
                        mids,
                        op,
                        confirmed: true,
                        protect_after_unblock,
                    };
                    let result = handle.relationships(req, cancel).await;
                    let _ = tx.send(UiMessage::BatchCompleted { result });
                    repaint();
                });
            }
            ConfirmAction::CleanScanQueue => {
                self.bulk_scans(BulkScanOp::Clean);
            }
            ConfirmAction::RemoveScanTask { id, .. } => {
                self.update_scan_task(id, ScanOp::Remove, false);
            }
            ConfirmAction::StopService => {
                self.initiate_shutdown();
            }
            ConfirmAction::BatchRemoveUnblockProtections { owner, mids } => {
                self.begin_busy();
                self.clear_banners();
                self.list.selected_mids.clear();
                let handle = self.handle.clone();
                let tx = self.tx.clone();
                let repaint = self.repaint.clone();
                self.runtime.spawn(async move {
                    let res = handle
                        .remove_unblock_protections(owner, mids, true)
                        .await;
                    let (notice, mapped) = match res {
                        Ok(removed) => {
                            (Some(format!("已解除 {removed} 项取消拉黑保护。")), Ok(()))
                        }
                        Err(e) => (None, Err(e)),
                    };
                    let _ = tx.send(UiMessage::ActionFinished {
                        notice,
                        reload_current: true,
                        refresh_dashboard: true,
                        navigate_to: None,
                        result: mapped,
                    });
                    repaint();
                });
            }
            ConfirmAction::RemoveSingleProtection { owner, mid, kind } => {
                self.change_protection(owner, mid, ProtectionChange::Remove(kind));
            }
        }
    }

    pub fn change_protection(&mut self, owner: AccountRef, mid: Mid, change: ProtectionChange) {
        if matches!(change, ProtectionChange::Remove(ProtectionKind::Unblock)) {
            self.list.selected_mids.remove(&mid);
        }
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.set_protection(owner, mid, change).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: None,
                reload_current: true,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn review_candidate(&mut self, owner: AccountRef, mid: Mid, review: ReviewOp) {
        self.list.selected_mids.remove(&mid);
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.review_candidate(owner, mid, review).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: None,
                reload_current: true,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn set_blacklist_retention(&mut self, owner: AccountRef, mids: Vec<Mid>, retain: bool) {
        if mids.is_empty() {
            return;
        }
        if self.list.black_retained_only && !retain {
            for mid in &mids {
                self.list.selected_mids.remove(mid);
            }
        } else if mids.len() > 1 {
            self.list.selected_mids.clear();
        }
        let notice = if retain {
            "已加入保留拉黑名单。".to_string()
        } else {
            "已移出保留拉黑名单。".to_string()
        };
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.set_retention(owner, mids, retain).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: Some(notice),
                reload_current: true,
                refresh_dashboard: false,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn load_engine(&mut self) {
        self.begin_busy();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.engine().await;
            let _ = tx.send(UiMessage::EngineLoaded {
                seq,
                result,
                notice: None,
            });
            repaint();
        });
    }

    pub fn save_engine(&mut self, config: RuleConfig) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.set_engine(config).await;
            let _ = tx.send(UiMessage::EngineLoaded {
                seq,
                result,
                notice: Some("规则已保存。规则有变化时，自动拉黑会关闭。".to_string()),
            });
            if let Ok(recheck) = handle.recheck(0).await {
                let _ = tx.send(UiMessage::RecheckLoaded {
                    seq,
                    result: Ok(recheck),
                    notice: None,
                });
            }
            repaint();
        });
    }

    pub fn load_recheck(&mut self, offset: Count) {
        self.begin_busy();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.recheck(offset).await;
            let _ = tx.send(UiMessage::RecheckLoaded {
                seq,
                result,
                notice: None,
            });
            repaint();
        });
    }

    pub fn begin_recheck(&mut self) {
        let video = self.rules.recheck_video.trim().to_string();
        let mid_raw = self.rules.recheck_mid.trim();
        let mid = if mid_raw.is_empty() {
            None
        } else {
            match mid_raw.parse::<Mid>() {
                Ok(v) if v > 0 => Some(v),
                _ => {
                    self.set_error("账号 MID 无效，请输入正整数。");
                    return;
                }
            }
        };
        let filter = RecheckFilter {
            video: if video.is_empty() { None } else { Some(video) },
            mid,
            mode: self.rules.recheck_mode.to_contract(),
        };
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.begin_recheck(filter).await.map(Some);
            let _ = tx.send(UiMessage::RecheckLoaded {
                seq,
                result,
                notice: None,
            });
            repaint();
        });
    }

    pub fn apply_recheck(&mut self, run_id: RunId) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.apply_recheck(run_id).await.map(Some);
            let _ = tx.send(UiMessage::RecheckLoaded {
                seq,
                result,
                notice: Some("已更新本地判定及候选名单。".to_string()),
            });
            repaint();
        });
    }

    pub fn load_stored_comment(&mut self, rpid: Rpid) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.stored_comment(rpid).await;
            let _ = tx.send(UiMessage::StoredCommentLoaded { seq, result });
            repaint();
        });
    }

    pub fn run_debug_input(&mut self, input: DebugInput) {
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.debug_rules(input).await;
            let _ = tx.send(UiMessage::DebugCompleted { result });
            repaint();
        });
    }

    pub fn annotate_debug(&mut self, index: usize, sample: DetectionSample, label: Label) {
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.annotate(sample, label.clone()).await;
            let _ = tx.send(UiMessage::Annotated {
                index,
                label,
                result,
            });
            repaint();
        });
    }

    pub fn load_local_model_config(&self) {
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.local_model_config().await;
            let _ = tx.send(UiMessage::LocalModelConfigLoaded { result });
            repaint();
        });
    }

    pub fn persist_local_model_config(&self) {
        let cfg = LocalModelConfig {
            endpoint: ModelEndpoint {
                address: self.debug.address.trim().to_string(),
                provider: self.debug.provider.clone(),
            },
            model: self.debug.model.trim().to_string(),
        };
        let handle = self.handle.clone();
        self.runtime.spawn(async move {
            let _ = handle.set_local_model_config(cfg).await;
        });
    }

    pub fn refresh_local_models(&mut self, show_error: bool) {
        self.debug.model_loading = true;
        if show_error {
            self.debug.model_error = None;
        }
        let endpoint = ModelEndpoint {
            address: self.debug.address.trim().to_string(),
            provider: self.debug.provider.clone(),
        };
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.local_models(endpoint, Cancel::new()).await;
            let _ = tx.send(UiMessage::LocalModelsLoaded { show_error, result });
            repaint();
        });
    }

    pub fn run_local_model_check(&mut self) {
        let text = self.debug.sample_text.clone();
        let model = self.debug.model.trim().to_string();
        if text.trim().is_empty() || model.is_empty() {
            return;
        }
        self.debug.model_result = None;
        self.debug.model_error = None;
        self.begin_busy();
        let endpoint = ModelEndpoint {
            address: self.debug.address.trim().to_string(),
            provider: self.debug.provider.clone(),
        };
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle
                .check_model(endpoint, model, text, Cancel::new())
                .await;
            let _ = tx.send(UiMessage::ModelCheckCompleted { result });
            repaint();
        });
    }

    pub fn start_qr_login(&mut self) {
        self.cancel_active_qr_login();
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.begin_login(Cancel::new()).await;
            let _ = tx.send(UiMessage::QrChallengeReady { result });
            repaint();
        });
    }

    fn start_qr_polling(&mut self, challenge_id: ChallengeId) {
        let cancel = Cancel::new();
        self.login.poll_cancel = Some(cancel.clone());
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let mut delay = Duration::from_millis(1800);
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = tokio::time::sleep(delay) => {}
                }
                delay = Duration::from_millis(2500);
                let result = handle.poll_login(challenge_id, cancel.clone()).await;
                let done = matches!(
                    result,
                    Ok(LoginStatus::Logged(_) | LoginStatus::Expired) | Err(_)
                );
                if tx
                    .send(UiMessage::QrPollResult {
                        challenge_id,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
                repaint();
                if done {
                    break;
                }
            }
        });
    }

    pub fn cancel_active_qr_login(&mut self) {
        if let Some(cancel) = self.login.poll_cancel.take() {
            cancel.cancel();
        }
        if let Some(challenge) = self.login.challenge.take() {
            self.login.qr_dirty = true;
            let handle = self.handle.clone();
            self.runtime.spawn(async move {
                let _ = handle.cancel_login(challenge.id).await;
            });
        }
    }

    pub fn logout(&mut self) {
        self.cancel_active_qr_login();
        self.login.status = None;
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.logout().await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: Some("已退出本地登录。".to_string()),
                reload_current: false,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn save_settings(&mut self) {
        let logged = self.is_logged_in();
        let owner = self.current_account();
        let change = SettingsChange {
            owner,
            sync_minutes: self.settings.sync_minutes,
            interval_ms: self.settings.interval_ms,
            workers: self.settings.workers,
            unfollow_hours: self.settings.unfollow_hours,
            automatic: self.settings.automatic,
            risk_accepted: self.settings.risk_accepted,
            rotate_blacklist: if logged {
                Some(self.settings.rotate_blacklist)
            } else {
                None
            },
        };
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.set_settings(change).await;
            let _ = tx.send(UiMessage::ActionFinished {
                notice: Some("设置已保存。".to_string()),
                reload_current: false,
                refresh_dashboard: true,
                navigate_to: None,
                result,
            });
            repaint();
        });
    }

    pub fn load_backups(&mut self) {
        self.begin_busy();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.backups().await;
            let _ = tx.send(UiMessage::BackupsLoaded {
                seq,
                result,
                notice: None,
            });
            repaint();
        });
    }

    pub fn create_backup_now(&mut self) {
        self.begin_busy();
        self.clear_banners();
        let seq = self.route_seq;
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = match handle.create_backup().await {
                Ok(_) => handle.backups().await,
                Err(e) => Err(e),
            };
            let _ = tx.send(UiMessage::BackupsLoaded {
                seq,
                result,
                notice: Some("备份已写入数据目录的 backups 文件夹。".to_string()),
            });
            repaint();
        });
    }

    pub fn export_current_list(&mut self, format: ExportFormat) {
        let route = self.route();
        let Some(query) = self.build_export_query(route) else {
            return;
        };
        let slug = match route {
            Route::Candidates => "candidates",
            Route::Blacklist => "black",
            Route::ManualWhitelist => "manual",
            Route::Detections => "detections",
            _ => "list",
        };
        let default_name = format!("biliguard-{slug}.{}", export_format_ext(format));
        let ext = export_format_ext(format);
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter(ext.to_uppercase(), &[ext])
            .save_file()
        else {
            return;
        };
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle
                .export_list_to_file(query, format, path, Cancel::new())
                .await;
            let _ = tx.send(UiMessage::ExportFinished { result });
            repaint();
        });
    }

    pub fn export_annotations(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("biliguard-ai-annotations.jsonl")
            .add_filter("JSONL", &["jsonl"])
            .save_file()
        else {
            return;
        };
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle
                .export_annotations_to_file(path, Cancel::new())
                .await;
            let _ = tx.send(UiMessage::ExportFinished { result });
            repaint();
        });
    }

    pub fn export_backup(&mut self, name: String) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&name)
            .add_filter("SQLite 数据库备份", &["db"])
            .save_file()
        else {
            return;
        };
        self.begin_busy();
        self.clear_banners();
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let result = handle.export_backup_to_file(name, path.clone()).await;
            let _ = tx.send(UiMessage::BackupExportFinished {
                dest_path: path,
                result,
            });
            repaint();
        });
    }

    pub fn initiate_shutdown(&mut self) {
        if self.modal.shutdown.active {
            return;
        }
        self.cancel_active_qr_login();
        self.modal.close_prompt_open = false;
        self.modal.confirm = None;
        self.modal.shutdown = ShutdownOverlay {
            active: true,
            stage: "正在保存扫描断点并关闭数据库…".to_string(),
            done: false,
        };
        let handle = self.handle.clone();
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            if let Err(err) = handle.request_shutdown().await {
                let _ = tx.send(UiMessage::ActionFinished {
                    notice: None,
                    reload_current: false,
                    refresh_dashboard: false,
                    navigate_to: None,
                    result: Err(err),
                });
                repaint();
            }
        });
    }

    pub fn prompt_relation_confirm(&mut self, op: RelationshipOp, mids: Vec<Mid>) {
        if mids.is_empty() {
            return;
        }
        let Some(owner) = self.current_account() else {
            self.set_error(format!("请先登录再执行{}操作。", relationship_op_label(&op)));
            return;
        };
        self.modal.confirm = Some(ConfirmAction::ApplyRelation {
            owner,
            op,
            mids,
            protect_after_unblock: self.list.protect_after_unblock,
        });
    }

    pub fn can_select_list_row(&self, row: &ListRow) -> bool {
        let current_mid = self.current_account().map(|a| a.mid);
        match (self.route(), row) {
            (Route::Blacklist, ListRow::Black(_)) => true,
            (Route::Protection, ListRow::Protection(r)) => {
                matches!(r.kind, ProtectionKind::Unblock)
            }
            (Route::Detections, ListRow::Detection(r)) => {
                !r.stale
                    && r.protection.is_none()
                    && !matches!(r.block_state, BlockState::Blocked)
            }
            (Route::Candidates, ListRow::Candidate(r)) => {
                !self.list.candidates_reviewed && Some(r.mid) != current_mid
            }
            _ => false,
        }
    }
}
