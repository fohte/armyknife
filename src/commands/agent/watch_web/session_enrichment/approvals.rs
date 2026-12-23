//! What is known about the pull requests whose approval is waited for, kept by
//! tq task so that it reads like the task's blockers.

use std::collections::HashMap;

use super::SessionEnrichmentCache;
use super::cache::BlockerMetadata;
use crate::commands::agent::wait::Lookup;
use crate::commands::agent::watch_web::blockers::SessionBlockerView;
use crate::infra::github::PrNumberQuery;

impl SessionEnrichmentCache {
    #[cfg(test)]
    pub(in crate::commands::agent::watch_web) fn with_approval_lookup(
        mut self,
        lookup: crate::commands::agent::watch_web::approvals::ApprovalLookup,
    ) -> Self {
        self.approval_lookup = lookup;
        self
    }

    pub(in crate::commands::agent::watch_web) async fn look_up_approvals(
        &self,
        queries: Vec<PrNumberQuery>,
    ) -> Lookup {
        (self.approval_lookup)(queries).await
    }

    pub(in crate::commands::agent::watch_web) fn approvals(&self) -> BlockerMetadata {
        self.approvals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(in crate::commands::agent::watch_web) fn seed_approvals(
        &self,
        task_id: &str,
        views: Vec<SessionBlockerView>,
    ) {
        if views.is_empty() {
            return;
        }
        let mut next = self.approvals();
        let cached = next.entry(task_id.to_owned()).or_default();
        cached.retain(|old| views.iter().all(|new| new.references != old.references));
        cached.extend(views);
        self.replace_approvals(next);
    }

    pub(in crate::commands::agent::watch_web) fn replace_approvals(
        &self,
        next: HashMap<String, Vec<SessionBlockerView>>,
    ) {
        {
            let mut current = self
                .approvals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if *current == next {
                return;
            }
            *current = next;
        }
        self.blockers.updates.notify();
    }

    pub(super) fn append_approvals(&self, blockers: &mut BlockerMetadata) {
        for (task_id, views) in self.approvals() {
            blockers.entry(task_id).or_default().extend(views);
        }
    }
}
