//! What Later waits need to hear from GitHub: approvals, and changes requested
//! on merge waits. tq cannot express either: it clears a blocker only when the
//! pull request is merged or closed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, mpsc, watch};

use super::blockers::{SessionBlockerState, SessionBlockerView, blocker_from_target};
use super::session_enrichment::SessionEnrichmentCache;
use super::session_state::is_canonical_github_blocker_url;
use super::until_done::target_views;
use crate::commands::agent::store::{self, WatchWebTargetCondition};
use crate::commands::agent::types::{Session, WaitTarget};
use crate::commands::agent::wait::{LiveSource, Lookup, Progress, ends_on_changes};
use crate::infra::github::{IssueOrPrKind, PrNumberQuery};

const PREFIX: &str = "approved:";
const POLL_INTERVAL: Duration = Duration::from_secs(60);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct ApprovalTarget<'a> {
    pub(super) url: &'a str,
    query: PrNumberQuery,
}

/// Reads an `approved:<pull request URL>` target.
pub(super) fn parse(target: &str) -> Option<ApprovalTarget<'_>> {
    let url = target.strip_prefix(PREFIX)?;
    if !is_canonical_github_blocker_url(url) {
        return None;
    }
    Some(ApprovalTarget {
        url,
        query: PrNumberQuery::from_github_url(url)?,
    })
}

pub(super) type ApprovalFuture = Pin<Box<dyn Future<Output = Lookup> + Send>>;

/// Fetches the states of pull requests. A failed lookup leaves no entry.
pub(super) type ApprovalLookup = Arc<dyn Fn(Vec<PrNumberQuery>) -> ApprovalFuture + Send + Sync>;

pub(super) fn live_lookup() -> ApprovalLookup {
    Arc::new(|queries: Vec<PrNumberQuery>| -> ApprovalFuture {
        Box::pin(async move {
            // The HTTP client has no timeout of its own, and a hung request
            // would stop all later polls.
            tokio::time::timeout(LOOKUP_TIMEOUT, Lookup::fetch(&LiveSource, &queries, &[]))
                .await
                .unwrap_or_else(|_| {
                    tracing::warn!("timed out looking up pull request approvals");
                    Lookup::default()
                })
        })
    })
}

/// Whether changes requested end the merge wait on `target` that `session`
/// registered at `registered_at`.
pub(super) fn ends_merge_wait(
    target: &str,
    registered_at: Option<DateTime<Utc>>,
    session: &Session,
    lookup: &Lookup,
) -> bool {
    merge_target(target).is_some_and(|(merge, _)| {
        lookup.progress(&merge, registered_at, &session.created_pr_urls)
            == Progress::ChangesRequested
    })
}

/// Reads a merge target naming a pull request.
fn merge_target(target: &str) -> Option<(WaitTarget, PrNumberQuery)> {
    let query = PrNumberQuery::from_github_url(target)?;
    let merge = WaitTarget::PullRequest {
        owner: query.owner.clone(),
        repo: query.repo.clone(),
        number: query.number,
    };
    Some((merge, query))
}

/// Changes requested count only when `registered_at`, when the wait was saved,
/// is known.
fn view(
    target: &str,
    query: &PrNumberQuery,
    lookup: &Lookup,
    registered_at: Option<DateTime<Utc>>,
) -> SessionBlockerView {
    let progress = lookup.progress(
        &WaitTarget::PullRequestApproval {
            owner: query.owner.clone(),
            repo: query.repo.clone(),
            number: query.number,
        },
        registered_at,
        &[],
    );
    let item = lookup.github.get(query).and_then(Option::as_ref);
    let mut view = blocker_from_target(target);
    view.state = match progress {
        Progress::Approved | Progress::Merged | Progress::ChangesRequested => {
            SessionBlockerState::Resolved
        }
        Progress::ClosedWithoutMerging => SessionBlockerState::Failed,
        _ => SessionBlockerState::Waiting,
    };
    if progress == Progress::Merged && !item.is_some_and(|item| item.approved) {
        view.condition = Some(WatchWebTargetCondition::Merged);
    }
    if progress == Progress::ChangesRequested {
        view.condition = Some(WatchWebTargetCondition::ChangesRequested);
    }
    if let Some(item) = item.filter(|item| !item.title.is_empty()) {
        view.title.clone_from(&item.title);
    }
    view
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CheckError {
    NotAPullRequest,
    Unavailable,
}

/// Views of the approval targets among `targets`, once each is confirmed to
/// name an existing pull request.
pub(super) async fn check(
    enrichment: Option<&SessionEnrichmentCache>,
    targets: &[String],
) -> Result<Vec<SessionBlockerView>, CheckError> {
    let approvals = targets
        .iter()
        .filter_map(|target| Some((target, parse(target)?.query)))
        .collect::<Vec<_>>();
    if approvals.is_empty() {
        return Ok(Vec::new());
    }
    let Some(enrichment) = enrichment else {
        return Err(CheckError::Unavailable);
    };
    let queries = approvals.iter().map(|(_, query)| query.clone()).collect();
    let found = enrichment.look_up_approvals(queries).await;
    approvals
        .iter()
        .map(|(target, query)| match found.github.get(query) {
            None => Err(CheckError::Unavailable),
            Some(Some(item)) if item.kind == IssueOrPrKind::PullRequest => {
                Ok(view(target, query, &found, None))
            }
            Some(_) => Err(CheckError::NotAPullRequest),
        })
        .collect()
}

pub(super) fn wait_targets(
    views: &[SessionBlockerView],
    targets: &[String],
) -> Vec<store::WatchWebWaitTarget> {
    target_views(views, targets)
        .into_iter()
        .map(|view| store::WatchWebWaitTarget {
            id: view.id,
            kind: store::WatchWebWaitTargetKind::GithubPullRequest,
            reference: view.reference,
            title: view.title,
            url: view.url,
            state: view.state,
            condition: view.condition,
        })
        .collect()
}

/// Puts what was built separately for the approval targets and the others back
/// in the order of `targets`.
pub(super) fn in_request_order<T>(targets: &[String], approvals: Vec<T>, others: Vec<T>) -> Vec<T> {
    let mut approvals = approvals.into_iter();
    let mut others = others.into_iter();
    targets
        .iter()
        .filter_map(|target| {
            if parse(target).is_some() {
                approvals.next()
            } else {
                others.next()
            }
        })
        .collect()
}

/// Refreshes what is known about the pull requests being waited for, and returns
/// whether any wait on GitHub has settled, or `None` when there is none.
async fn poll(
    read_store: &store::WatchWebReadStore,
    enrichment: &SessionEnrichmentCache,
) -> Option<bool> {
    let seeds = enrichment.approval_seeds();
    let Some((waits, waiting_sessions)) = super::until_done::load_waits(read_store.clone()).await
    else {
        // Not knowing is no reason to stop asking.
        return Some(false);
    };
    let mut wanted = BTreeMap::new();
    let mut own_merges = Vec::new();
    // A wait left on a closed or archived session must not keep GitHub polled.
    for (wait, session) in waits.iter().filter_map(|wait| {
        let session = waiting_sessions
            .iter()
            .find(|session| session.session_id == wait.session_id)?;
        Some((wait, session))
    }) {
        for target in &wait.targets {
            if let Some(approval) = parse(target) {
                let (_, registered_at) = wanted
                    .entry((wait.task_id.as_str(), target.as_str()))
                    .or_insert((approval.query, None));
                // The latest one, so that a review which predates any of the
                // waits on a shared view ends none of them.
                *registered_at = (*registered_at).max(wait.registered_at);
            } else if wait.registered_at.is_some()
                // Other merge waits end through tq alone, so GitHub is not asked.
                && let Some((merge, query)) = merge_target(target)
                && ends_on_changes(&merge, &session.created_pr_urls)
            {
                own_merges.push((query, target, wait.registered_at, session));
            }
        }
    }
    if wanted.is_empty() && own_merges.is_empty() {
        enrichment.replace_approvals(HashMap::new(), seeds);
        return None;
    }
    let queries = wanted
        .values()
        .map(|(query, _)| query.clone())
        .chain(own_merges.iter().map(|(query, ..)| query.clone()))
        .collect::<HashSet<_>>();
    let found = Arc::new(
        enrichment
            .look_up_approvals(queries.into_iter().collect())
            .await,
    );
    // Before the caller wakes the until-done worker, which reads them.
    enrichment.replace_pull_request_states(Arc::clone(&found));
    let previous = enrichment.approvals();
    let mut settled = own_merges
        .iter()
        .any(|(_, target, registered_at, session)| {
            ends_merge_wait(target, *registered_at, session, &found)
        });
    let mut next = HashMap::<String, Vec<SessionBlockerView>>::new();
    for ((task_id, target), (query, registered_at)) in wanted {
        let mut view = view(target, &query, &found, registered_at);
        if !found.github.contains_key(&query)
            && let Some(known) = previous
                .get(task_id)
                .into_iter()
                .flatten()
                .find(|known| known.references == view.references)
        {
            view.title.clone_from(&known.title);
        }
        settled |= !view.is_waiting();
        next.entry(task_id.to_owned()).or_default().push(view);
    }
    enrichment.replace_approvals(next, seeds);
    Some(settled)
}

/// Polls GitHub while a pull request is waited for. `wakeup` is sent after every
/// poll that finds a settled target, not only the first: the until-done worker
/// skips a wait whose tq metadata is stale, and nothing else would retry it.
pub(super) async fn run_poller(
    read_store: store::WatchWebReadStore,
    enrichment: SessionEnrichmentCache,
    wakeup: mpsc::Sender<()>,
    mut store_events: broadcast::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
) {
    // The channel is closed from the start when the store cannot be watched.
    let mut store_watched = true;
    while !*shutdown.borrow() {
        let settled = poll(&read_store, &enrichment).await;
        if settled == Some(true) {
            let _ = wakeup.try_send(());
        }
        // GitHub sends this process no event for a review, so it has to ask.
        // ast-grep-ignore: no-polling-timer
        tokio::select! {
            _ = shutdown.changed() => break,
            // Without store events, a new wait is found only by looking.
            () = tokio::time::sleep(POLL_INTERVAL), if settled.is_some() || !store_watched => {}
            // Only a change to the session store can start a wait.
            event = store_events.recv(), if settled.is_none() && store_watched => {
                store_watched = !matches!(event, Err(broadcast::error::RecvError::Closed));
            }
        }
    }
}

#[cfg(test)]
mod tests;
