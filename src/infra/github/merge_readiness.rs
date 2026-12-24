//! Since when a pull request has needed nothing but the user's merge.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

use super::pr::{PrCiState, PrMergeableState, PrProgressInfo, PrState};
use super::review_state::{Author, Reviews};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    is_draft: bool,
    created_at: DateTime<Utc>,
    review_decision: Option<String>,
    review_requests: Option<Connection<ReviewRequest>>,
    latest_opinionated_reviews: Option<Reviews>,
    timeline_items: Connection<ReadyForReviewEvent>,
    commits: Connection<CommitNode>,
}

#[derive(Deserialize)]
struct Connection<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRequest {
    requested_reviewer: Option<Author>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadyForReviewEvent {
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    // shortcut: only the first 100 checks are read, so a later one that finished last is
    // missed; paginate if a repository runs that many.
    contexts: Connection<Check>,
}

/// A check run carries `completedAt`, a commit status `createdAt`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Check {
    completed_at: Option<DateTime<Utc>>,
    created_at: Option<DateTime<Utc>>,
}

/// `None` while the pull request cannot be merged, is a draft, or awaits a person's review.
/// The time comes from GitHub's records alone, so that fetching again does not move it.
pub(super) fn ready_to_merge_since(
    node: &Value,
    progress: &PrProgressInfo,
) -> Option<DateTime<Utc>> {
    // Keep in step with `isPullRequestMergeable` in agent-watch-web.
    if progress.pull_request.state != PrState::Open
        || progress.mergeable == Some(PrMergeableState::Conflicting)
        || progress.ci_state != PrCiState::Successful
        || progress.head_sha.is_none()
    {
        return None;
    }
    let node = Node::deserialize(node).ok()?;
    if node.is_draft || awaits_review(&node) {
        return None;
    }

    let checks = node
        .commits
        .nodes
        .iter()
        .filter_map(|node| node.commit.status_check_rollup.as_ref())
        .flat_map(|rollup| &rollup.contexts.nodes)
        .filter_map(|check| check.completed_at.or(check.created_at));
    let approvals = node
        .latest_opinionated_reviews
        .iter()
        .flat_map(|reviews| &reviews.nodes)
        .filter(|review| review.state == "APPROVED")
        .filter_map(|review| review.submitted_at);
    let undrafted = node.timeline_items.nodes.iter().map(|e| e.created_at);
    checks
        .chain(approvals)
        .chain(undrafted)
        .chain([node.created_at])
        .max()
}

fn awaits_review(node: &Node) -> bool {
    let is_person = |author: &Option<Author>| {
        author
            .as_ref()
            .is_none_or(|author| author.typename != "Bot")
    };
    match node.review_decision.as_deref() {
        Some(decision) => decision != "APPROVED",
        // Null where the repository requires no review.
        None => {
            node.review_requests
                .iter()
                .flat_map(|requests| &requests.nodes)
                .any(|request| is_person(&request.requested_reviewer))
                || node
                    .latest_opinionated_reviews
                    .iter()
                    .flat_map(|reviews| &reviews.nodes)
                    .any(|review| review.state == "CHANGES_REQUESTED" && is_person(&review.author))
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use rstest::rstest;
    use serde_json::{Value, json};

    use crate::infra::github::pr::parse_pr_progress_node;

    const CREATED_AT: &str = "2026-01-01T00:00:00Z";
    const CHECKED_AT: &str = "2026-01-02T00:00:00Z";
    const LATER: &str = "2026-01-03T00:00:00Z";

    /// A mergeable pull request, with the top-level fields of `changes` replaced.
    fn since(changes: Value) -> Option<DateTime<Utc>> {
        let mut node = json!({
            "number": 7,
            "title": "Sample change",
            "state": "OPEN",
            "url": "https://github.com/example-org/sample/pull/7",
            "mergedAt": null,
            "headRefOid": "sample-head",
            "mergeable": "MERGEABLE",
            "isDraft": false,
            "createdAt": CREATED_AT,
            "reviewDecision": null,
            "reviewRequests": { "nodes": [] },
            "latestOpinionatedReviews": { "nodes": [] },
            "timelineItems": { "nodes": [] },
            "commits": commits("SUCCESS", json!([{ "completedAt": CHECKED_AT }])),
        });
        if let (Some(node), Value::Object(changes)) = (node.as_object_mut(), changes) {
            node.extend(changes);
        }
        parse_pr_progress_node(&node).and_then(|progress| progress.ready_to_merge_since)
    }

    fn commits(state: &str, checks: Value) -> Value {
        json!({ "nodes": [{ "commit": {
            "statusCheckRollup": { "state": state, "contexts": { "nodes": checks } },
        } }] })
    }

    fn request(reviewer: Value) -> Value {
        json!({ "nodes": [{ "requestedReviewer": reviewer }] })
    }

    fn review(state: &str, author: &str) -> Value {
        json!({ "nodes": [{
            "state": state,
            "submittedAt": LATER,
            "author": { "__typename": author },
        }] })
    }

    #[rstest]
    #[case::mergeable(json!({}), Some(CHECKED_AT))]
    #[case::mergeability_unknown(json!({ "mergeable": "UNKNOWN" }), Some(CHECKED_AT))]
    #[case::mergeability_missing(json!({ "mergeable": null }), Some(CHECKED_AT))]
    #[case::conflicting(json!({ "mergeable": "CONFLICTING" }), None)]
    #[case::closed(json!({ "state": "CLOSED" }), None)]
    #[case::merged(json!({ "mergedAt": LATER }), None)]
    #[case::checks_running(json!({ "commits": commits("PENDING", json!([])) }), None)]
    #[case::checks_failed(json!({ "commits": commits("FAILURE", json!([])) }), None)]
    #[case::no_head_sha(json!({ "headRefOid": null }), None)]
    #[case::draft(json!({ "isDraft": true }), None)]
    #[case::review_required(json!({ "reviewDecision": "REVIEW_REQUIRED" }), None)]
    #[case::changes_requested_by_decision(
        json!({ "reviewDecision": "CHANGES_REQUESTED" }),
        None
    )]
    #[case::approved_despite_a_pending_request(
        json!({
            "reviewDecision": "APPROVED",
            "reviewRequests": request(json!({ "__typename": "User" })),
        }),
        Some(CHECKED_AT)
    )]
    #[case::person_requested(
        json!({ "reviewRequests": request(json!({ "__typename": "User" })) }),
        None
    )]
    #[case::team_requested(
        json!({ "reviewRequests": request(json!({ "__typename": "Team" })) }),
        None
    )]
    #[case::unreadable_reviewer_requested(
        json!({ "reviewRequests": request(json!(null)) }),
        None
    )]
    #[case::bot_requested(
        json!({ "reviewRequests": request(json!({ "__typename": "Bot" })) }),
        Some(CHECKED_AT)
    )]
    #[case::person_requests_changes(
        json!({ "latestOpinionatedReviews": review("CHANGES_REQUESTED", "User") }),
        None
    )]
    #[case::bot_requests_changes(
        json!({ "latestOpinionatedReviews": review("CHANGES_REQUESTED", "Bot") }),
        Some(CHECKED_AT)
    )]
    #[case::since_the_approval(
        json!({ "latestOpinionatedReviews": review("APPROVED", "User") }),
        Some(LATER)
    )]
    #[case::since_leaving_draft(
        json!({ "timelineItems": { "nodes": [{ "createdAt": LATER }] } }),
        Some(LATER)
    )]
    #[case::since_the_last_check(
        json!({ "commits": commits(
            "SUCCESS",
            json!([{ "createdAt": LATER }, { "completedAt": CHECKED_AT }]),
        ) }),
        Some(LATER)
    )]
    #[case::since_creation_when_checked_before(
        json!({ "createdAt": LATER }),
        Some(LATER)
    )]
    fn tells_since_when_a_pull_request_only_needs_merging(
        #[case] changes: Value,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            since(changes),
            expected.and_then(|at| at.parse::<DateTime<Utc>>().ok()),
        );
    }
}
