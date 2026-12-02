use crate::*;

#[derive(Clone, Debug)]
pub struct EventEnvelope {
    pub sequence: u64,
    pub at: UnixSeconds,
    pub event: BackendEvent,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum Lifecycle {
    Running,
    Stopping,
    Stopped,
}
#[derive(Clone, Debug)]
pub enum ChangeScope {
    Accounts,
    Settings,
    Scans,
    Tracking,
    Ranking,
    Detections,
    Lists,
    Protection,
    Rules,
    Recheck,
    Backups,
    Logs,
    Actions,
}
#[derive(Clone, Debug)]
pub enum WarningKind {
    ScanPlatformLimit,
    AccountExpired,
    CookieRefresh,
    FollowSync,
    Ranking,
    Tracking,
}
#[derive(Clone, Debug)]
pub struct Warning {
    pub kind: WarningKind,
    pub detail: String,
}
#[derive(Clone, Debug)]
pub enum Severity {
    Debug,
    Info,
    Warn,
    Error,
}
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub level: Severity,
    pub component: String,
    pub message: String,
}
#[derive(Clone, Debug)]
pub enum BackendEvent {
    Lifecycle(Lifecycle),
    Changed(ChangeScope),
    AccountChanged(AccountState),
    FollowChanged(FollowState),
    TrackingChanged(TrackingState),
    RankingChanged(RankingState),
    ScanChanged {
        id: TaskId,
        status: ScanStatus,
    },
    QrLoginStateChanged(QrLoginEvent),
    RecheckProgress(Option<RecheckView>),
    BatchRelationProgress(BatchProgressEvent),
    BatchRelationFinished(BatchResult),
    ShutdownProgress {
        stage: String,
        done: bool,
    },
    ActionRecorded(AccountAction),
    AuditRecorded(OperationLog),
    BackupCreated(BackupInfo),
    WarningChanged {
        kind: WarningKind,
        current: Option<Warning>,
    },
    Diagnostic(Diagnostic),
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum ErrorKind {
    InvalidInput,
    NotFound,
    AuthenticationRequired,
    SessionExpired,
    AccountChanged,
    ConfirmationRequired,
    IncompleteFollowSnapshot,
    Protected,
    Conflict,
    StaleRuleVersion,
    PlatformLimited,
    BlacklistFull,
    RelationUnverified,
    Upstream,
    ModelUnavailable,
    DataDirectoryInUse,
    UnsupportedSchema,
    CorruptSession,
    Storage,
    Io,
    Timeout,
    Busy,
    Cancelled,
    ShuttingDown,
    Internal,
}
#[derive(Clone, Debug)]
pub struct ServiceError {
    pub kind: ErrorKind,
    pub message: String,
    pub field: Option<String>,
    pub upstream_code: Option<i32>,
    pub retry_after_ms: Option<u64>,
    pub recoverable: bool,
}
#[derive(Clone, Debug)]
pub struct BatchProgressEvent {
    pub batch_id: BatchId,
    pub done: Count,
    pub total: Count,
    pub latest: ActionResult,
    pub stop: Option<BatchStop>,
    pub finished: bool,
    pub error: Option<ServiceError>,
}
#[derive(Clone, Debug)]
pub enum QrLoginEvent {
    Ready(QrChallenge),
    Status {
        id: ChallengeId,
        status: LoginStatus,
    },
    Failed {
        id: ChallengeId,
        error: ServiceError,
    },
}

impl ServiceError {
    /// Builds a non-retryable error without a field or upstream code.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            field: None,
            upstream_code: None,
            retry_after_ms: None,
            recoverable: false,
        }
    }
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ServiceError {}
