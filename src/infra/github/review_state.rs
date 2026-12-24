//! Whether issues and pull requests are closed, merged or reviewed.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::client::GitHubClient;
use super::error::Result;
use super::issue_or_pr::{IssueOrPrKind, IssueOrPrState};
use super::pr_number::PrNumberQuery;

/// Where an issue or pull request stands for someone waiting on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueOrPrProgress {
    pub kind: IssueOrPrKind,
    pub title: String,
    /// A draft pull request is `Open`.
    pub state: IssueOrPrState,
    /// Whether reviews approve the pull request; false for an issue.
    pub approved: bool,
    /// When the newest standing review that requests changes was submitted.
    pub changes_requested_at: Option<DateTime<Utc>>,
}

const PROGRESS_FIELDS: &str = "__typename \
     ... on Issue { title issueState: state } \
     ... on PullRequest { title pullRequestState: state reviewDecision \
     latestOpinionatedReviews(first: 100, writersOnly: true) \
     { nodes { state submittedAt author { __typename } } } }";

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum ProgressNode {
    Issue {
        title: String,
        #[serde(rename = "issueState")]
        state: IssueOrPrState,
    },
    PullRequest {
        title: String,
        #[serde(rename = "pullRequestState")]
        state: IssueOrPrState,
        #[serde(rename = "reviewDecision")]
        review_decision: Option<String>,
        #[serde(rename = "latestOpinionatedReviews")]
        reviews: Option<Reviews>,
    },
}

#[derive(Deserialize)]
pub(super) struct Reviews {
    pub(super) nodes: Vec<Review>,
}

#[derive(Deserialize)]
pub(super) struct Review {
    pub(super) state: String,
    #[serde(rename = "submittedAt")]
    pub(super) submitted_at: Option<DateTime<Utc>>,
    pub(super) author: Option<Author>,
}

#[derive(Deserialize)]
pub(super) struct Author {
    #[serde(rename = "__typename")]
    pub(super) typename: String,
}

fn is_approved(review_decision: Option<&str>, reviews: &[Review]) -> bool {
    match review_decision {
        Some(decision) => decision == "APPROVED",
        // Null where the repository requires no review.
        None => {
            reviews.iter().any(|review| {
                review.state == "APPROVED"
                    && review
                        .author
                        .as_ref()
                        .is_some_and(|author| author.typename != "Bot")
            }) && !reviews
                .iter()
                .any(|review| review.state == "CHANGES_REQUESTED")
        }
    }
}

impl From<ProgressNode> for IssueOrPrProgress {
    fn from(node: ProgressNode) -> Self {
        match node {
            ProgressNode::Issue { title, state } => Self {
                kind: IssueOrPrKind::Issue,
                title,
                state,
                approved: false,
                changes_requested_at: None,
            },
            ProgressNode::PullRequest {
                title,
                state,
                review_decision,
                reviews,
            } => {
                let reviews = reviews.map_or_else(Vec::new, |reviews| reviews.nodes);
                Self {
                    kind: IssueOrPrKind::PullRequest,
                    title,
                    state,
                    approved: is_approved(review_decision.as_deref(), &reviews),
                    changes_requested_at: reviews
                        .iter()
                        .filter(|review| review.state == "CHANGES_REQUESTED")
                        .filter_map(|review| review.submitted_at)
                        .max(),
                }
            }
        }
    }
}

impl GitHubClient {
    /// Looks up how far issues and pull requests are.
    ///
    /// A query maps to `None` when GitHub reports that the number or its
    /// repository does not exist, and has no entry when its lookup failed.
    pub async fn get_issue_or_pr_progress_batch(
        &self,
        queries: &[PrNumberQuery],
    ) -> Result<HashMap<PrNumberQuery, Option<IssueOrPrProgress>>> {
        let found = self
            .lookup_issues_or_pull_requests::<ProgressNode>(queries, PROGRESS_FIELDS)
            .await?;
        Ok(found
            .into_iter()
            .map(|(query, node)| (query, node.map(Into::into)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;
    use crate::infra::github::mock::GitHubMockServer;

    fn review(state: &str, author: &str) -> Value {
        json!({ "state": state, "author": { "__typename": author } })
    }

    #[rstest]
    #[case::decision_approved(json!("APPROVED"), vec![], true)]
    #[case::decision_requires_review(
        json!("REVIEW_REQUIRED"),
        vec![review("APPROVED", "User")],
        false
    )]
    #[case::decision_requests_changes(json!("CHANGES_REQUESTED"), vec![], false)]
    #[case::no_decision_without_reviews(json!(null), vec![], false)]
    #[case::no_decision_approved_by_a_person(
        json!(null),
        vec![review("APPROVED", "User")],
        true
    )]
    #[case::no_decision_approved_by_a_bot(json!(null), vec![review("APPROVED", "Bot")], false)]
    #[case::no_decision_approved_by_a_deleted_account(
        json!(null),
        vec![json!({ "state": "APPROVED", "author": null })],
        false
    )]
    #[case::no_decision_with_changes_requested(
        json!(null),
        vec![review("APPROVED", "User"), review("CHANGES_REQUESTED", "User")],
        false
    )]
    #[tokio::test]
    async fn judges_whether_reviews_approve_a_pull_request(
        #[case] review_decision: Value,
        #[case] reviews: Vec<Value>,
        #[case] approved: bool,
    ) {
        let mock = GitHubMockServer::start().await;
        mock.graphql_writer_reviews(json!({
            "data": {
                "repo0": {
                    "item0": {
                        "__typename": "PullRequest",
                        "title": "Sample change",
                        "pullRequestState": "OPEN",
                        "reviewDecision": review_decision,
                        "latestOpinionatedReviews": { "nodes": reviews },
                    },
                },
            },
        }))
        .await;
        let query = PrNumberQuery {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 1,
        };

        assert_eq!(
            mock.client()
                .get_issue_or_pr_progress_batch(std::slice::from_ref(&query))
                .await
                .unwrap(),
            HashMap::from([(
                query,
                Some(IssueOrPrProgress {
                    kind: IssueOrPrKind::PullRequest,
                    title: "Sample change".to_string(),
                    state: IssueOrPrState::Open,
                    approved,
                    changes_requested_at: None,
                }),
            )]),
        );
    }

    #[tokio::test]
    async fn reads_the_state_of_an_issue() {
        let mock = GitHubMockServer::start().await;
        mock.graphql_issues_or_pull_requests(json!({
            "data": {
                "repo0": {
                    "item0": { "__typename": "Issue", "title": "Sample issue", "issueState": "CLOSED" },
                },
            },
        }))
        .await;
        let query = PrNumberQuery {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 1,
        };

        assert_eq!(
            mock.client()
                .get_issue_or_pr_progress_batch(std::slice::from_ref(&query))
                .await
                .unwrap(),
            HashMap::from([(
                query,
                Some(IssueOrPrProgress {
                    kind: IssueOrPrKind::Issue,
                    title: "Sample issue".to_string(),
                    state: IssueOrPrState::Closed,
                    approved: false,
                    changes_requested_at: None,
                }),
            )]),
        );
    }

    #[tokio::test]
    async fn reads_when_changes_were_last_requested() {
        let reviewed = |state: &str, at: &str| json!({ "state": state, "submittedAt": at, "author": { "__typename": "User" } });
        let mock = GitHubMockServer::start().await;
        mock.graphql_writer_reviews(json!({
            "data": {
                "repo0": {
                    "item0": {
                        "__typename": "PullRequest",
                        "title": "Sample change",
                        "pullRequestState": "OPEN",
                        "reviewDecision": "CHANGES_REQUESTED",
                        "latestOpinionatedReviews": { "nodes": [
                            reviewed("CHANGES_REQUESTED", "2026-01-01T00:00:00Z"),
                            reviewed("CHANGES_REQUESTED", "2026-01-03T00:00:00Z"),
                            reviewed("APPROVED", "2026-01-04T00:00:00Z"),
                            reviewed("CHANGES_REQUESTED", "2026-01-02T00:00:00Z"),
                        ] },
                    },
                },
            },
        }))
        .await;
        let query = PrNumberQuery {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 1,
        };

        assert_eq!(
            mock.client()
                .get_issue_or_pr_progress_batch(std::slice::from_ref(&query))
                .await
                .unwrap(),
            HashMap::from([(
                query,
                Some(IssueOrPrProgress {
                    kind: IssueOrPrKind::PullRequest,
                    title: "Sample change".to_string(),
                    state: IssueOrPrState::Open,
                    approved: false,
                    changes_requested_at: Some("2026-01-03T00:00:00Z".parse().unwrap()),
                }),
            )]),
        );
    }
}
