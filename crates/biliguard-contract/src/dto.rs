use crate::*;

pub type PageIndex = u32; // 旧本地清单从 0 开始，每页 50 条
#[derive(Clone, Debug)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: Count,
    pub index: PageIndex,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub struct AccountRef {
    pub mid: Mid,
    pub epoch: u64,
} // 登录/登出改变 epoch，正常续期沿用
#[derive(Clone, Debug)]
pub struct AccountState {
    pub current: Option<AccountRef>,
    pub name: String,
    pub face: String,
    pub logged: bool,
    pub expired: bool,
    pub cookie_error: Option<String>,
}
#[derive(Clone, Debug)]
pub enum FollowStatus {
    Waiting,
    Running,
    Ok,
    Failed,
    Stale,
}
#[derive(Clone, Debug)]
pub struct FollowState {
    pub status: FollowStatus,
    pub error: Option<String>,
    pub expected: Count,
    pub count: Count,
    pub last: Option<UnixSeconds>,
    pub complete: bool,
}
#[derive(Clone, Debug)]
pub struct Dashboard {
    pub account: AccountState,
    pub follow: FollowState,
    pub whitelist: Count,
    pub manual: Count,
    pub candidates: Count,
    pub detected_users: Count,
    pub blocked: Count,
    pub black_synced: Option<UnixSeconds>,
    pub action_failures: Count,
    pub queued: Count,
    pub running: Count,
    pub cpu_percent: f64,
    pub resident_memory_bytes: u64,
    pub db_bytes: u64,
    pub settings: Settings,
    pub ranking: RankingState,
    pub scan_alert: Option<String>,
    pub scan_speed: ScanSpeed,
    pub scan_speeds: Vec<ScanSpeed>,
}
#[derive(Clone, Debug)]
pub struct Settings {
    pub sync_minutes: u32,
    pub interval_ms: u32,
    pub workers: u32,
    pub unfollow_hours: u32,
    pub automatic_armed: bool,
    pub rotate_blacklist: bool,
}
#[derive(Clone, Debug)]
pub struct SettingsChange {
    pub owner: Option<AccountRef>,
    pub sync_minutes: u32,
    pub interval_ms: u32,
    pub workers: u32,
    pub unfollow_hours: u32,
    pub automatic: bool,
    pub risk_accepted: bool,
    pub rotate_blacklist: Option<bool>,
}
#[derive(Clone, Debug)]
pub enum SpeedPreset {
    Low,
    Balanced,
    Fast,
}
#[derive(Clone, Debug)]
pub enum SpeedKey {
    Preset(SpeedPreset),
    Custom,
}
#[derive(Clone, Debug)]
pub struct ScanSpeed {
    pub key: SpeedKey,
    pub label: String,
    pub workers: u32,
    pub interval_ms: u32,
}
#[derive(Clone, Debug)]
pub struct RankingChange {
    pub enabled: bool,
    pub region: Option<u16>,
}
#[derive(Clone, Debug)]
pub struct RankingState {
    pub enabled: bool,
    pub region: u16,
    pub next: Option<UnixSeconds>,
    pub message: String,
}
#[derive(Clone, Debug)]
pub enum TrackingMode {
    Videos,
    Dynamic,
    Both,
}
#[derive(Clone, Debug)]
pub enum TrackingChange {
    Off,
    Track {
        uploader: String,
        mode: TrackingMode,
    },
}
#[derive(Clone, Debug)]
pub struct TrackingState {
    pub uploader: Option<Mid>,
    pub mode: Option<TrackingMode>,
    pub next: Option<UnixSeconds>,
    pub message: String,
}
#[derive(Clone, Debug)]
pub struct VideoSearch {
    pub query: String,
    pub page: u32,
    pub uploader: Option<String>,
}
#[derive(Clone, Debug)]
pub struct VideoPage {
    pub items: Vec<MediaTarget>,
    pub page: u32,
    pub total_pages: u32,
}
#[derive(Clone, Debug)]
pub struct DynamicPage {
    pub items: Vec<MediaTarget>,
    pub next: Option<String>,
}
#[derive(Clone, Debug)]
pub struct MediaTarget {
    pub aid: Aid,
    pub bvid_or_dynamic_label: String,
    pub title: String,
    pub mid: Mid,
    pub published: UnixSeconds,
    pub expected: Count,
    pub uploader: Option<String>,
    pub scanned: bool,
    pub dynamic: Option<DynamicTarget>,
}
#[derive(Clone, Debug)]
pub struct DynamicTarget {
    pub comment_oid: i64,
    pub comment_type: i32,
}
#[derive(Clone, Debug)]
pub enum ScanOrigin {
    Manual,
    Ranking,
    Tracking,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum ScanStatus {
    Queued,
    Running,
    Paused,
    Failed,
    Done,
    Removed,
}
#[derive(Clone, Debug)]
pub enum ScanOp {
    Pause,
    Resume,
    Remove,
    Rescan,
}
#[derive(Clone, Debug)]
pub enum BulkScanOp {
    Pause,
    Resume,
    Clean,
}
#[derive(Clone, Debug)]
pub struct ScanRow {
    pub id: TaskId,
    pub aid: Aid,
    pub bvid_or_dynamic_label: String,
    pub title: String,
    pub status: ScanStatus,
    pub error: Option<String>,
    pub updated: UnixSeconds,
    pub primary_done: bool,
    pub origin: ScanOrigin,
    pub primary_count: Count,
    pub secondary_count: Count,
    pub threads_done: Count,
    pub threads: Count,
    pub missing_replies: Count,
    pub expected: Count,
}
pub type ChallengeId = u64; // 应用内实例编号
#[derive(Clone, Debug)]
pub struct QrChallenge {
    pub id: ChallengeId,
    pub url: String,
    pub png: Vec<u8>,
    pub expires: UnixSeconds,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginStatus {
    Waiting,
    Scanned,
    Expired,
    Logged(AccountRef),
}
#[derive(Clone, Debug)]
pub enum SyncKind {
    Follow,
    Black,
}
#[derive(Clone, Debug)]
pub enum RelationshipOp {
    Block,
    Unblock,
}
#[derive(Clone, Debug)]
pub struct RelationshipRequest {
    pub batch_id: BatchId,
    pub owner: AccountRef,
    pub mids: Vec<Mid>,
    pub op: RelationshipOp,
    pub confirmed: bool,
    pub protect_after_unblock: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum ActionStatus {
    Pending,
    Verified,
    Failed,
    Unknown,
    Rejected,
    Resolved,
}
#[derive(Clone, Debug)]
pub struct ActionResult {
    pub mid: Mid,
    pub status: ActionStatus,
    pub detail: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum BatchStop {
    PlatformLimit,
    Cancelled,
    AccountChanged,
    SessionExpired,
    BlacklistFull,
    VerificationFailed,
}
#[derive(Clone, Debug)]
pub struct BatchResult {
    pub batch_id: BatchId,
    pub results: Vec<ActionResult>,
    pub stop: Option<BatchStop>,
    pub remaining: Vec<Mid>,
}
#[derive(Clone, Debug)]
pub enum ProtectionKind {
    Manual,
    Unfollow,
    Unblock,
}
#[derive(Clone, Debug)]
pub enum ProtectionChange {
    AddManual { note: String },
    Remove(ProtectionKind),
}
#[derive(Clone, Debug)]
pub enum NameScope {
    Manual,
    Protection,
}
#[derive(Clone, Debug)]
pub enum ReviewOp {
    FalsePositive,
    Ignore,
    Restore,
}
#[derive(Clone, Debug)]
pub enum ReviewKind {
    FalsePositive,
    Ignore,
}

#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum DetectionClass {
    AiConfirmed,
    AiLikely,
    HumanOriginal,
    Uncertain,
    WeakMatch,
    NoEvidence,
}
#[derive(Clone, Debug)]
pub enum BlockState {
    Blocked,
    Unblocked,
    Unknown,
}
#[derive(Clone, Debug)]
pub enum ProtectionState {
    SelfAccount,
    Follow,
    Manual,
    Protected,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReasonKey {
    Rule(String),
    NoRule(DetectionClass),
}
#[derive(Clone, Debug)]
pub struct ReasonCount {
    pub key: ReasonKey,
    pub label: String,
    pub count: Count,
}
#[derive(Clone, Debug, Default)]
pub struct DetectionFilter {
    pub q: String,
    pub mid: Option<Mid>,
    pub legacy: bool,
    pub verdict: Option<DetectionClass>,
    pub block: Option<BlockState>,
    pub reasons: Vec<ReasonKey>,
    pub sort_by_score: bool,
}
#[derive(Clone, Debug)]
pub enum ListFilter {
    Detections(DetectionFilter),
    Candidates {
        q: String,
        reviewed: bool,
        sort_by_score: bool,
    },
    Black {
        q: String,
        retained: bool,
        oldest_first: bool,
    },
    Follow {
        q: String,
    },
    Manual {
        q: String,
    },
    Protection {
        q: String,
    },
    Logs {
        q: String,
    },
    Actions {
        q: String,
    },
}
#[derive(Clone, Debug)]
pub struct ListQuery {
    pub owner: Option<AccountRef>,
    pub filter: ListFilter,
}
#[derive(Clone, Debug)]
pub enum SelectionFilter {
    Candidates { q: String },
    Black { q: String, retained: bool },
    Protection { q: String },
}
#[derive(Clone, Debug)]
pub enum ImportView {
    Candidates,
    Black,
    Detections,
}
#[derive(Clone, Debug)]
pub enum ExportFilter {
    Candidates {
        q: String,
        reviewed: bool,
        sort_by_score: bool,
    },
    Black {
        q: String,
        retained: bool,
        oldest_first: bool,
    },
    Manual {
        q: String,
    },
    Detections(DetectionFilter),
}
#[derive(Clone, Debug)]
pub struct ExportQuery {
    pub owner: Option<AccountRef>,
    pub filter: ExportFilter,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum ExportFormat {
    Csv,
    Json,
    Uid,
}
#[derive(Clone, Debug)]
pub enum ListRow {
    Detection(DetectionRow),
    Candidate(CandidateRow),
    Black(BlackRow),
    Follow(FollowRow),
    Manual(ManualRow),
    Protection(ProtectionRow),
    Log(OperationLog),
    Action(AccountAction),
}
#[derive(Clone, Debug)]
pub struct DetectionRow {
    pub rpid: Rpid,
    pub mid: Mid,
    pub name: String,
    pub video: String,
    pub title: String,
    pub body: String,
    pub posted: UnixSeconds,
    pub class: DetectionClass,
    pub rules: Vec<String>,
    pub keywords: Vec<String>,
    pub reason: String,
    pub detected: UnixSeconds,
    pub block_state: BlockState,
    pub protection: Option<ProtectionState>,
    pub rule_version: RuleVersion,
    pub stale: bool,
    pub score: Option<i32>,
    pub filter_hit: String,
}
#[derive(Clone, Debug)]
pub struct CandidateRow {
    pub mid: Mid,
    pub name: String,
    pub face: String,
    pub detected: UnixSeconds,
    pub hits: Count,
    pub videos: Count,
    pub score: Option<i32>,
    pub review_rpid: Option<Rpid>,
    pub signature: Option<String>,
    pub level: Option<i32>,
    pub verify: Option<i32>,
    pub vip: Option<i32>,
    pub review: Option<ReviewKind>,
}
#[derive(Clone, Debug)]
pub struct BlackRow {
    pub mid: Mid,
    pub name: String,
    pub face: String,
    pub since: Option<UnixSeconds>,
    pub retained: bool,
    pub video: Option<String>,
    pub body: Option<String>,
    pub reason: Option<String>,
    pub rpid: Option<Rpid>,
}
#[derive(Clone, Debug)]
pub struct FollowRow {
    pub mid: Mid,
    pub name: String,
    pub face: String,
    pub followed: UnixSeconds,
    pub synced: UnixSeconds,
}
#[derive(Clone, Debug)]
pub struct ManualRow {
    pub mid: Mid,
    pub name: String,
    pub note: String,
    pub created: UnixSeconds,
}
#[derive(Clone, Debug)]
pub struct ProtectionRow {
    pub mid: Mid,
    pub name: String,
    pub kind: ProtectionKind,
    pub until: UnixSeconds,
}
#[derive(Clone, Debug)]
pub struct OperationLog {
    pub id: i64,
    pub action: String,
    pub detail: String,
    pub time: UnixSeconds,
}
#[derive(Clone, Debug)]
pub struct AccountAction {
    pub id: i64,
    pub mid: Mid,
    pub name: String,
    pub action: RelationshipOp,
    pub status: ActionStatus,
    pub detail: String,
    pub time: UnixSeconds,
    pub automatic: bool,
}
#[derive(Clone, Debug)]
pub struct RuleConfig {
    pub threshold: i32,
    pub disabled: Vec<String>,
    pub custom: Vec<CustomRule>,
    pub avatar: bool,
    pub fingerprints: bool,
}
#[derive(Clone, Debug)]
pub enum CustomRuleKind {
    Keyword,
    Regex,
}
#[derive(Clone, Debug)]
pub struct CustomRule {
    pub name: String,
    pub pattern: String,
    pub kind: CustomRuleKind,
    pub weight: i32,
}
#[derive(Clone, Debug)]
pub struct EngineRule {
    pub id: String,
    pub label: String,
    pub pattern: String,
    pub weight: i32,
}
#[derive(Clone, Debug)]
pub struct EngineSettings {
    pub version: RuleVersion,
    pub source: String,
    pub commit: String,
    pub threshold: i32,
    pub config: RuleConfig,
    pub rules: Vec<EngineRule>,
}
#[derive(Clone, Debug)]
pub struct DetectionHistory {
    pub video: String,
    pub text: String,
    pub posted: Option<UnixSeconds>,
    pub is_reply: bool,
}
#[derive(Clone, Debug)]
pub struct DetectionSample {
    pub text: String,
    pub nickname: Option<String>,
    pub signature: Option<String>,
    pub mid: Option<Mid>,
    pub comment_id: Option<Rpid>,
    pub video: Option<String>,
    pub posted: Option<UnixSeconds>,
    pub history: Vec<DetectionHistory>,
    pub level: Option<i32>,
    pub verify: Option<i32>,
    pub vip: Option<i32>,
    pub avatar_blue: Option<f64>,
    pub is_reply: bool,
    pub is_up: bool,
}
#[derive(Clone, Debug)]
pub struct ScoreSignal {
    pub id: String,
    pub label: String,
    pub group: String,
    pub weight: i32,
    pub hit: Option<String>,
    pub pattern: Option<String>,
}
#[derive(Clone, Debug)]
pub struct OfflineScore {
    pub score: i32,
    pub raw: i32,
    pub text: i32,
    pub signals: Vec<ScoreSignal>,
}
#[derive(Clone, Debug)]
pub struct Evidence {
    pub class: DetectionClass,
    pub rules: Vec<String>,
    pub keywords: Vec<String>,
    pub normalized: String,
    pub reason: String,
    pub version: RuleVersion,
    pub mode: String,
    pub offline: OfflineScore,
}
#[derive(Clone, Debug)]
pub enum DebugInput {
    Sample(DetectionSample),
    Csv(String),
    Jsonl(String),
}
#[derive(Clone, Debug)]
pub struct DebugResult {
    pub input: DetectionSample,
    pub evidence: Evidence,
    pub protection: Option<String>,
    pub eligible: bool,
}
#[derive(Clone, Debug)]
pub enum Label {
    Ai,
    Human,
    Unknown,
}
#[derive(Clone, Debug)]
pub enum ModelProvider {
    Ollama,
    OpenAiCompatible,
}
#[derive(Clone, Debug)]
pub struct ModelEndpoint {
    pub address: String,
    pub provider: ModelProvider,
}
#[derive(Clone, Debug)]
pub struct LocalModelConfig {
    pub endpoint: ModelEndpoint,
    pub model: String,
}
#[derive(Clone, Debug)]
pub struct ModelResult {
    pub verdict: Label,
    pub reason: String,
}
#[derive(Clone, Debug)]
pub enum RecheckMode {
    All,
    Missed,
    Uncertain,
}
#[derive(Clone, Debug)]
pub struct RecheckFilter {
    pub video: Option<String>,
    pub mid: Option<Mid>,
    pub mode: RecheckMode,
}
#[derive(Clone, Debug, PartialEq, Eq, Copy)]
pub enum RecheckStatus {
    Running,
    Ready,
    Applied,
    Failed,
    Superseded,
}
#[derive(Clone, Debug)]
pub struct RecheckRun {
    pub id: RunId,
    pub version: RuleVersion,
    pub processed: Count,
    pub changed: Count,
    pub status: RecheckStatus,
}
#[derive(Clone, Debug)]
pub struct RecheckDiff {
    pub rpid: Rpid,
    pub mid: Mid,
    pub previous: Option<DetectionClass>,
    pub class: DetectionClass,
    pub score: Option<i32>,
    pub reason: String,
}
#[derive(Clone, Debug)]
pub struct RecheckView {
    pub run: RecheckRun,
    pub changes: Vec<RecheckDiff>,
    pub offset: Count,
    pub total_differences: Count,
    pub added: Count,
    pub removed: Count,
}
#[derive(Clone, Debug)]
pub enum BackupKind {
    Automatic,
    Manual,
    BeforeUpgrade,
    Legacy,
}
#[derive(Clone, Debug)]
pub struct BackupInfo {
    pub name: String,
    pub size_bytes: u64,
    pub modified: UnixSeconds,
    pub kind: BackupKind,
}
#[derive(Clone, Debug)]
pub struct LicenseEntry {
    pub name: &'static str,
    pub text: &'static str,
}
/// Correlation ID assigned by the caller before submitting a relationship batch.
pub type BatchId = u64;
#[derive(Clone, Debug)]
pub struct ExportSummary {
    pub rows: Count,
    pub path: std::path::PathBuf,
}
pub const RULE_CATALOG_SIZE: usize = 53;
pub const MAX_CUSTOM_RULES: usize = 20;
