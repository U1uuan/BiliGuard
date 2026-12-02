//! Formatting helpers, URL builders, and localized Chinese labels.

use biliguard_contract::*;

pub const RANKING_REGIONS: &[(u16, &str)] = &[
    (0, "全站"),
    (1, "动画"),
    (3, "音乐"),
    (4, "游戏"),
    (36, "知识"),
    (160, "生活"),
    (188, "科技"),
    (119, "鬼畜"),
];

pub const ALL_VERDICTS: &[DetectionClass] = &[
    DetectionClass::AiConfirmed,
    DetectionClass::AiLikely,
    DetectionClass::Uncertain,
    DetectionClass::WeakMatch,
    DetectionClass::NoEvidence,
    DetectionClass::HumanOriginal,
];

/// Formats a Unix timestamp in UTC+8 (zh-CN) as `YYYY/M/D HH:MM:SS`.
pub fn format_unix(ts: UnixSeconds) -> String {
    if ts <= 0 {
        return "—".to_string();
    }
    const CST_OFFSET: i64 = 8 * 3600;
    let local = ts.saturating_add(CST_OFFSET);
    let days = local.div_euclid(86_400);
    let secs_of_day = local.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year}/{month}/{day} {hour:02}:{minute:02}:{second:02}")
}

pub fn format_unix_opt(ts: Option<UnixSeconds>) -> String {
    ts.map(format_unix).unwrap_or_else(|| "—".to_string())
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

pub fn format_count(n: Count) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn format_mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
}

pub fn video_url(bvid_or_label: &str) -> String {
    if let Some(id) = bvid_or_label.strip_prefix("动态 ")
        && !id.is_empty()
        && id.chars().all(|c| c.is_ascii_digit())
    {
        return format!("https://www.bilibili.com/opus/{id}");
    }
    format!("https://www.bilibili.com/video/{bvid_or_label}")
}

pub fn comment_url(bvid_or_label: &str, rpid: Rpid) -> String {
    format!("{}?comment_on={rpid}", video_url(bvid_or_label))
}

pub fn profile_url(mid: Mid) -> String {
    format!("https://space.bilibili.com/{mid}")
}

pub fn coverage_label(row: &ScanRow) -> String {
    if row.expected == 0 {
        return "—".to_string();
    }
    let collected = row.primary_count.saturating_add(row.secondary_count);
    let pct = ((collected as f64 * 100.0) / row.expected as f64)
        .round()
        .clamp(0.0, 100.0) as u64;
    format!("{pct}%")
}

pub fn scan_status_label(status: ScanStatus) -> &'static str {
    match status {
        ScanStatus::Queued => "排队中",
        ScanStatus::Running => "进行中",
        ScanStatus::Paused => "已暂停",
        ScanStatus::Failed => "失败",
        ScanStatus::Done => "已完成",
        ScanStatus::Removed => "已移除",
    }
}

pub fn follow_status_label(status: &FollowStatus) -> &'static str {
    match status {
        FollowStatus::Waiting => "等待同步",
        FollowStatus::Running => "同步中",
        FollowStatus::Ok => "完整",
        FollowStatus::Failed => "失败",
        FollowStatus::Stale => "待确认",
    }
}

pub fn detection_class_label(class: DetectionClass) -> &'static str {
    match class {
        DetectionClass::AiConfirmed => "明确 AI 证据",
        DetectionClass::AiLikely => "疑似 AI",
        DetectionClass::HumanOriginal => "旧版无充分证据",
        DetectionClass::Uncertain => "待判定",
        DetectionClass::WeakMatch => "仅弱特征",
        DetectionClass::NoEvidence => "无有效证据",
    }
}

pub fn block_state_label(state: &BlockState) -> &'static str {
    match state {
        BlockState::Blocked => "已拉黑",
        BlockState::Unblocked => "未拉黑",
        BlockState::Unknown => "未核验",
    }
}

pub fn protection_state_label(state: &ProtectionState) -> &'static str {
    match state {
        ProtectionState::SelfAccount => "自己的账号",
        ProtectionState::Follow => "已关注",
        ProtectionState::Manual => "手动白名单",
        ProtectionState::Protected => "保护中",
    }
}

pub fn protection_kind_label(kind: &ProtectionKind) -> &'static str {
    match kind {
        ProtectionKind::Manual => "手动白名单",
        ProtectionKind::Unfollow => "取消关注冷却",
        ProtectionKind::Unblock => "取消拉黑豁免",
    }
}

pub fn action_status_label(status: ActionStatus) -> &'static str {
    match status {
        ActionStatus::Pending => "待核验",
        ActionStatus::Verified => "已核验",
        ActionStatus::Failed => "失败",
        ActionStatus::Unknown => "结果未知",
        ActionStatus::Rejected => "已拒绝",
        ActionStatus::Resolved => "已查询",
    }
}

pub fn relationship_op_label(op: &RelationshipOp) -> &'static str {
    match op {
        RelationshipOp::Block => "拉黑",
        RelationshipOp::Unblock => "取消拉黑",
    }
}

pub fn login_status_label(status: &LoginStatus) -> &'static str {
    match status {
        LoginStatus::Waiting => "等待扫码",
        LoginStatus::Scanned => "已扫码，请在手机上确认",
        LoginStatus::Expired => "二维码已失效",
        LoginStatus::Logged(_) => "登录成功",
    }
}

pub fn backup_kind_label(kind: &BackupKind) -> &'static str {
    match kind {
        BackupKind::Automatic => "自动",
        BackupKind::Manual => "手动",
        BackupKind::BeforeUpgrade => "升级前",
        BackupKind::Legacy => "旧版",
    }
}

pub fn recheck_status_label(status: RecheckStatus) -> &'static str {
    match status {
        RecheckStatus::Running => "进行中",
        RecheckStatus::Ready => "预览就绪",
        RecheckStatus::Applied => "已应用",
        RecheckStatus::Failed => "失败",
        RecheckStatus::Superseded => "已过期",
    }
}

pub fn batch_stop_label(stop: BatchStop) -> &'static str {
    match stop {
        BatchStop::PlatformLimit => "平台限制请求，已停止后续操作",
        BatchStop::Cancelled => "已手动停止后续操作",
        BatchStop::AccountChanged => "登录账号已变更，已停止后续操作",
        BatchStop::SessionExpired => "登录会话已失效，已停止后续操作",
        BatchStop::BlacklistFull => "B 站黑名单已达上限，已停止后续操作",
        BatchStop::VerificationFailed => "实时关系核验失败，已停止后续操作",
    }
}

pub fn annotation_label_text(label: &Label) -> &'static str {
    match label {
        Label::Ai => "确认为 AI",
        Label::Human => "确认为真人",
        Label::Unknown => "无法判断",
    }
}

pub fn review_kind_label(kind: Option<&ReviewKind>) -> &'static str {
    match kind {
        Some(ReviewKind::FalsePositive) => "已标误报",
        Some(ReviewKind::Ignore) => "已忽略",
        None => "待处理",
    }
}

pub fn tracking_mode_label(mode: &TrackingMode) -> &'static str {
    match mode {
        TrackingMode::Both => "投稿和动态",
        TrackingMode::Videos => "仅投稿",
        TrackingMode::Dynamic => "仅动态",
    }
}

pub fn model_provider_label(provider: &ModelProvider) -> &'static str {
    match provider {
        ModelProvider::Ollama => "Ollama",
        ModelProvider::OpenAiCompatible => "OpenAI 兼容接口",
    }
}

pub fn region_label(region: u16) -> &'static str {
    RANKING_REGIONS
        .iter()
        .find(|(id, _)| *id == region)
        .map(|(_, name)| *name)
        .unwrap_or("自定义分区")
}

pub fn export_format_ext(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Csv => "csv",
        ExportFormat::Json => "json",
        ExportFormat::Uid => "txt",
    }
}
