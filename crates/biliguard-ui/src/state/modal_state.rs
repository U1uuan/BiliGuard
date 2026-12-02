//! Confirmation modals (all 6 original confirm flows), close-window dialog,
//! license viewer modal, and graceful shutdown overlay state.

use biliguard_contract::{AccountRef, Mid, ProtectionKind, RelationshipOp, TaskId};

/// All 6 confirmation flows matching `window.confirm(...)` in the original Svelte app.
#[derive(Clone, Debug)]
pub enum ConfirmAction {
    /// 1. Block or unblock one or more accounts.
    ApplyRelation {
        owner: AccountRef,
        op: RelationshipOp,
        mids: Vec<Mid>,
        protect_after_unblock: bool,
    },
    /// 2. Clean all unfinished scan tasks.
    CleanScanQueue,
    /// 3. Remove a single scan task record.
    RemoveScanTask {
        id: TaskId,
        title: String,
    },
    /// 4. Safe shutdown / stop service.
    StopService,
    /// 5. Batch remove unblock exemptions.
    BatchRemoveUnblockProtections {
        owner: AccountRef,
        mids: Vec<Mid>,
    },
    /// 6. Remove a single protection record.
    RemoveSingleProtection {
        owner: AccountRef,
        mid: Mid,
        kind: ProtectionKind,
    },
}

impl ConfirmAction {
    pub fn title(&self) -> &'static str {
        match self {
            ConfirmAction::ApplyRelation { op, .. } => match op {
                RelationshipOp::Block => "确认拉黑账号",
                RelationshipOp::Unblock => "确认取消拉黑",
            },
            ConfirmAction::CleanScanQueue => "清理扫描队列",
            ConfirmAction::RemoveScanTask { .. } => "移除任务记录",
            ConfirmAction::StopService => "安全停止并退出",
            ConfirmAction::BatchRemoveUnblockProtections { .. } => "批量解除取消拉黑保护",
            ConfirmAction::RemoveSingleProtection { .. } => "解除账号保护",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ConfirmAction::ApplyRelation { op, mids, .. } => {
                let verb = match op {
                    RelationshipOp::Block => "拉黑",
                    RelationshipOp::Unblock => "取消拉黑",
                };
                format!("确认{verb} {} 个账号？", mids.len())
            }
            ConfirmAction::CleanScanQueue => {
                "清理所有未完成扫描任务？已采集的评论会保留。".to_string()
            }
            ConfirmAction::RemoveScanTask { title, .. } => {
                format!("移除「{title}」的任务记录？已采集的评论会保留。")
            }
            ConfirmAction::StopService => {
                "保存扫描断点并退出 BiliGuard？".to_string()
            }
            ConfirmAction::BatchRemoveUnblockProtections { mids, .. } => {
                format!("解除所选 {} 个账号的取消拉黑保护？", mids.len())
            }
            ConfirmAction::RemoveSingleProtection { .. } => "解除该账号的保护？".to_string(),
        }
    }

    pub fn is_danger(&self) -> bool {
        matches!(
            self,
            ConfirmAction::ApplyRelation {
                op: RelationshipOp::Block,
                ..
            } | ConfirmAction::BatchRemoveUnblockProtections { .. }
                | ConfirmAction::RemoveSingleProtection { .. }
                | ConfirmAction::CleanScanQueue
        )
    }

    pub fn confirm_label(&self) -> &'static str {
        match self {
            ConfirmAction::ApplyRelation {
                op: RelationshipOp::Block,
                ..
            } => "确认拉黑",
            ConfirmAction::ApplyRelation {
                op: RelationshipOp::Unblock,
                ..
            } => "确认取消拉黑",
            ConfirmAction::CleanScanQueue => "确认清理",
            ConfirmAction::RemoveScanTask { .. } => "确认移除",
            ConfirmAction::StopService => "保存并退出",
            ConfirmAction::BatchRemoveUnblockProtections { .. }
            | ConfirmAction::RemoveSingleProtection { .. } => "确认解除",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ShutdownOverlay {
    pub active: bool,
    pub stage: String,
    pub done: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ModalState {
    pub confirm: Option<ConfirmAction>,
    pub close_prompt_open: bool,
    pub license_viewer_open: bool,
    pub shutdown: ShutdownOverlay,
}
