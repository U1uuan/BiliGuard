//! Batch relationship operation progress & cancellation state machine.

use std::collections::BTreeSet;

use biliguard_contract::{
    ActionResult, BatchId, BatchProgressEvent, BatchResult, BatchStop, Cancel, Count, Mid,
    RelationshipOp,
};

#[derive(Clone, Debug)]
pub struct ActiveBatch {
    pub batch_id: BatchId,
    pub op: RelationshipOp,
    pub done: Count,
    pub total: Count,
    pub stop_requested: bool,
    pub cancel: Cancel,
}

#[derive(Clone, Debug, Default)]
pub struct BatchState {
    pub active: Option<ActiveBatch>,
    pub results: Vec<ActionResult>,
    pub last_stop: Option<BatchStop>,
}

impl BatchState {
    pub fn start(
        &mut self,
        batch_id: BatchId,
        op: RelationshipOp,
        total: Count,
        cancel: Cancel,
    ) {
        self.results.clear();
        self.last_stop = None;
        self.active = Some(ActiveBatch {
            batch_id,
            op,
            done: 0,
            total,
            stop_requested: false,
            cancel,
        });
    }

    pub fn request_stop(&mut self) -> bool {
        if let Some(active) = self.active.as_mut()
            && !active.stop_requested
        {
            active.stop_requested = true;
            active.cancel.cancel();
            return true;
        }
        false
    }

    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    /// Applies an incremental progress event and returns the finalized MID if matched.
    pub fn apply_progress(&mut self, event: &BatchProgressEvent) -> Option<Mid> {
        let active = self.active.as_mut()?;
        if active.batch_id != event.batch_id {
            return None;
        }
        active.done = event.done;
        active.total = event.total;
        if let Some(stop) = event.stop {
            self.last_stop = Some(stop);
        }
        let mid = event.latest.mid;
        if let Some(existing) = self.results.iter_mut().find(|r| r.mid == mid) {
            *existing = event.latest.clone();
        } else {
            self.results.push(event.latest.clone());
        }
        if event.finished {
            self.active = None;
        }
        Some(mid)
    }

    /// Reconciles the authoritative `BatchResult` returned by `Handle::relationships`
    /// or `BackendEvent::BatchRelationFinished`, and removes completed MIDs from `selected`.
    pub fn finish(&mut self, result: BatchResult, selected: &mut BTreeSet<Mid>) -> bool {
        if let Some(active) = &self.active
            && active.batch_id != result.batch_id
        {
            return false;
        }
        let completed: BTreeSet<Mid> = result.results.iter().map(|r| r.mid).collect();
        selected.retain(|mid| !completed.contains(mid));
        self.results = result.results;
        self.last_stop = result.stop;
        self.active = None;
        true
    }
}
