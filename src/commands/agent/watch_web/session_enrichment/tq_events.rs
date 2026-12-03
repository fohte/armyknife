use std::collections::HashSet;

use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent};

use super::cache::invalidate_key;
use super::task_metadata_fetch::{TqRefreshPlan, task_ids_from_tq_event};
use super::{SessionEnrichmentCache, SessionTaskMetadata};

impl SessionEnrichmentCache {
    pub(in crate::commands::agent::watch_web) async fn apply_tq_event(&self, event: &TqEvent) {
        match event {
            TqEvent::Connected => {
                self.tq
                    .invalidate_with(true, || {
                        *self
                            .pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) =
                            Some(TqRefreshPlan::full());
                    })
                    .await;
                self.blockers.invalidate(true).await;
                self.tq.updates.notify();
            }
            TqEvent::Change(
                event @ TqChangeEvent {
                    resource: TqChangeResource::Task | TqChangeResource::Github,
                    ..
                },
            ) => {
                let task_ids = task_ids_from_tq_event(event);
                let mut plan = TqRefreshPlan::default();
                plan.include_event(event);
                let session_ids = if task_ids.is_empty() {
                    HashSet::new()
                } else {
                    let state = self.tq.state.lock().await;
                    sessions_linked_to_tasks(&state.value, &task_ids)
                };
                plan.session_ids = session_ids.clone();
                plan.needs_task_session_resolution = !task_ids.is_empty() && session_ids.is_empty();
                if plan.refresh_all {
                    self.tq
                        .invalidate_with(false, || {
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                } else {
                    self.tq
                        .invalidate_keys_with(&session_ids, || {
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                }
                if !task_ids.is_empty() {
                    self.blockers.invalidate_keys(&task_ids).await;
                }
                self.tq.updates.notify();
            }
            TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Unknown,
                ..
            }) => {
                self.tq
                    .invalidate_with(false, || {
                        *self
                            .pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) =
                            Some(TqRefreshPlan::full());
                    })
                    .await;
                self.blockers.invalidate(false).await;
                self.tq.updates.notify();
            }
            TqEvent::Change(
                event @ TqChangeEvent {
                    resource: TqChangeResource::Project,
                    ..
                },
            ) => {
                let state = self.tq.state.lock().await;
                let session_ids = sessions_linked_to_project(&state.value, event.id.as_deref());
                drop(state);
                if session_ids.is_empty() {
                    return;
                }
                let mut plan = TqRefreshPlan::default();
                plan.include_event(event);
                plan.session_ids = session_ids.clone();
                self.tq
                    .invalidate_keys_with(&session_ids, || {
                        self.pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert_with(TqRefreshPlan::default)
                            .include_plan(plan);
                    })
                    .await;
                self.tq.updates.notify();
            }
            TqEvent::Change(
                event @ TqChangeEvent {
                    resource: TqChangeResource::AgentSession,
                    ..
                },
            ) => {
                let mut plan = TqRefreshPlan::default();
                plan.include_event(event);
                let session_ids = plan.session_ids.clone();
                if plan.refresh_all {
                    self.tq
                        .invalidate_with(false, || {
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                } else {
                    self.tq
                        .invalidate_keys_with(&session_ids, || {
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                }
                self.tq.updates.notify();
            }
            TqEvent::Change(_) => {}
        }
    }
}

pub(super) async fn resolve_pending_session_ids(cache: &SessionEnrichmentCache) -> HashSet<String> {
    let mut state = cache.tq.state.lock().await;
    let mut pending = cache
        .pending_tq_refresh
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let needs_resolution = pending
        .as_ref()
        .is_some_and(|plan| plan.needs_task_session_resolution);
    if needs_resolution {
        let task_ids = pending
            .as_ref()
            .map(|plan| plan.task_ids.clone())
            .unwrap_or_default();
        let linked_session_ids = sessions_linked_to_tasks(&state.value, &task_ids);
        if linked_session_ids.is_empty() {
            let links_are_incomplete = state.refresh_in_flight
                || state
                    .last_requested
                    .keys()
                    .any(|session_id| !state.value.links.contains_key(session_id));
            if !links_are_incomplete {
                let remove_pending = if let Some(plan) = pending.as_mut() {
                    plan.needs_task_session_resolution = false;
                    plan.session_ids.is_empty() && !plan.refresh_all && !plan.refresh_projects
                } else {
                    false
                };
                if remove_pending {
                    *pending = None;
                }
            }
        } else {
            if let Some(plan) = pending.as_mut() {
                plan.session_ids.extend(linked_session_ids.iter().cloned());
                plan.needs_task_session_resolution = false;
            }
            for session_id in &linked_session_ids {
                invalidate_key(&mut state, session_id);
            }
        }
    }
    pending
        .as_ref()
        .map(|plan| plan.session_ids.clone())
        .unwrap_or_default()
}

fn sessions_linked_to_tasks(
    metadata: &SessionTaskMetadata,
    task_ids: &HashSet<String>,
) -> HashSet<String> {
    metadata
        .links
        .iter()
        .filter(|(_, tasks)| tasks.iter().any(|task| task_ids.contains(&task.task_id)))
        .map(|(session_id, _)| session_id.clone())
        .collect()
}

fn sessions_linked_to_project(
    metadata: &SessionTaskMetadata,
    project_id: Option<&str>,
) -> HashSet<String> {
    let task_ids = metadata
        .task_project_ids
        .iter()
        .filter(|(_, cached_project_id)| {
            project_id.is_none_or(|project_id| cached_project_id.as_str() == project_id)
        })
        .map(|(task_id, _)| task_id.clone())
        .collect::<HashSet<_>>();
    metadata
        .links
        .iter()
        .filter(|(_, tasks)| tasks.iter().any(|task| task_ids.contains(&task.task_id)))
        .map(|(session_id, _)| session_id.clone())
        .collect()
}
