//! What is known about the pull requests waited for on GitHub: approval waits,
//! kept by tq task so that they read like the task's blockers, and the states
//! from the last poll, which also cover merge waits.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::SessionEnrichmentCache;
use super::cache::BlockerMetadata;
use crate::commands::agent::store::WatchWebTargetCondition;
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

    /// The pull requests as the last poll found them.
    pub(in crate::commands::agent::watch_web) fn pull_request_states(&self) -> Arc<Lookup> {
        self.pull_request_states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(in crate::commands::agent::watch_web) fn replace_pull_request_states(
        &self,
        states: Arc<Lookup>,
    ) {
        *self
            .pull_request_states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = states;
    }

    pub(in crate::commands::agent::watch_web) fn approvals(&self) -> BlockerMetadata {
        self.approvals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(in crate::commands::agent::watch_web) fn approval_seeds(&self) -> u64 {
        self.approval_seeds.load(Ordering::SeqCst)
    }

    pub(in crate::commands::agent::watch_web) fn seed_approvals(
        &self,
        task_id: &str,
        views: Vec<SessionBlockerView>,
    ) {
        if views.is_empty() {
            return;
        }
        {
            let mut current = self
                .approvals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let cached = current.entry(task_id.to_owned()).or_default();
            cached.retain(|old| views.iter().all(|new| new.references != old.references));
            cached.extend(views);
            self.approval_seeds.fetch_add(1, Ordering::SeqCst);
        }
        self.blockers.updates.notify();
    }

    /// Replaces the states with those of a poll that started when
    /// `approval_seeds` returned `seeds`. Targets seeded since are unknown to
    /// that poll, so they are kept. A target seeded since may also be one
    /// registered again, so the changes requested that the poll counted from the
    /// earlier registration are dropped.
    pub(in crate::commands::agent::watch_web) fn replace_approvals(
        &self,
        mut next: BlockerMetadata,
        seeds: u64,
    ) {
        {
            let mut current = self
                .approvals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.approval_seeds() != seeds {
                for views in next.values_mut() {
                    views.retain(|view| {
                        view.condition != Some(WatchWebTargetCondition::ChangesRequested)
                    });
                }
                for (task_id, views) in current.iter() {
                    let polled = next.entry(task_id.clone()).or_default();
                    for view in views {
                        if polled.iter().all(|new| new.references != view.references) {
                            polled.push(view.clone());
                        }
                    }
                }
            }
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
