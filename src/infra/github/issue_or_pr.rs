//! Batched lookup of issues and pull requests by number.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::client::GitHubClient;
use super::error::Result;
use super::pr_number::{BATCH_SIZE, PrNumberQuery, number_batch};

/// Whether a number belongs to an issue or a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueOrPrKind {
    Issue,
    PullRequest,
}

/// State of an issue or pull request as GitHub shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all(serialize = "snake_case", deserialize = "UPPERCASE"))]
pub enum IssueOrPrState {
    Open,
    Draft,
    Merged,
    Closed,
}

/// Title and state of an issue or pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueOrPr {
    pub kind: IssueOrPrKind,
    pub title: String,
    pub state: IssueOrPrState,
}

// The two `state` fields have different GraphQL types, so each needs its own alias.
const ISSUE_OR_PR_FIELDS: &str = "__typename \
     ... on Issue { title issueState: state } \
     ... on PullRequest { title pullRequestState: state isDraft }";

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum IssueOrPrNode {
    Issue {
        title: String,
        #[serde(rename = "issueState")]
        state: IssueOrPrState,
    },
    PullRequest {
        title: String,
        #[serde(rename = "pullRequestState")]
        state: IssueOrPrState,
        #[serde(rename = "isDraft")]
        is_draft: bool,
    },
}

impl From<IssueOrPrNode> for IssueOrPr {
    fn from(node: IssueOrPrNode) -> Self {
        match node {
            IssueOrPrNode::Issue { title, state } => Self {
                kind: IssueOrPrKind::Issue,
                title,
                state,
            },
            IssueOrPrNode::PullRequest {
                title,
                state,
                is_draft,
            } => Self {
                kind: IssueOrPrKind::PullRequest,
                title,
                // A closed draft keeps `isDraft`, but GitHub shows it as closed.
                state: if is_draft && state == IssueOrPrState::Open {
                    IssueOrPrState::Draft
                } else {
                    state
                },
            },
        }
    }
}

impl GitHubClient {
    /// Looks up issues and pull requests by number.
    ///
    /// A query maps to `None` when GitHub reports that the number or its
    /// repository does not exist, and has no entry when its lookup failed.
    pub async fn get_issues_or_pull_requests_batch(
        &self,
        queries: &[PrNumberQuery],
    ) -> Result<HashMap<PrNumberQuery, Option<IssueOrPr>>> {
        let found = self
            .lookup_issues_or_pull_requests::<IssueOrPrNode>(queries, ISSUE_OR_PR_FIELDS)
            .await?;
        Ok(found
            .into_iter()
            .map(|(query, node)| (query, node.map(Into::into)))
            .collect())
    }

    /// Fetches `fields` of each issue or pull request, with the same meaning of
    /// `None` and a missing entry as `get_issues_or_pull_requests_batch`.
    pub(super) async fn lookup_issues_or_pull_requests<T: DeserializeOwned>(
        &self,
        queries: &[PrNumberQuery],
        fields: &str,
    ) -> Result<HashMap<PrNumberQuery, Option<T>>> {
        let mut results = HashMap::new();
        for chunk in queries.chunks(BATCH_SIZE) {
            let batch = number_batch(chunk, |number| {
                format!("issueOrPullRequest(number: {number}) {{ {fields} }}")
            });
            let (data, not_found): (serde_json::Value, _) = self
                .graphql_with_not_found_paths(&batch.query, batch.variables)
                .await?;

            for (query, (repo_alias, item_alias)) in chunk.iter().zip(&batch.aliases) {
                if let Ok(node) = T::deserialize(&data[repo_alias][item_alias]) {
                    results.insert(query.clone(), Some(node));
                } else if not_found.iter().any(|path| {
                    // The path stops at the repository when that is what is missing.
                    !path.is_empty()
                        && path
                            .iter()
                            .zip([repo_alias, item_alias])
                            .all(|(segment, alias)| segment == alias)
                }) {
                    results.insert(query.clone(), None);
                }
            }
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::infra::github::mock::GitHubMockServer;

    fn query(repo: &str, number: u64) -> PrNumberQuery {
        PrNumberQuery {
            owner: "example-org".to_string(),
            repo: repo.to_string(),
            number,
        }
    }

    fn found(kind: IssueOrPrKind, title: &str, state: IssueOrPrState) -> Option<IssueOrPr> {
        Some(IssueOrPr {
            kind,
            title: title.to_string(),
            state,
        })
    }

    #[tokio::test]
    async fn tells_found_missing_and_failed_numbers_apart() {
        let mock = GitHubMockServer::start().await;
        // Repositories are aliased in name order: missing, private, sample.
        mock.graphql_issues_or_pull_requests(json!({
            "data": {
                "repo0": null,
                "repo1": null,
                "repo2": {
                    "item0": { "__typename": "Issue", "title": "Open issue", "issueState": "OPEN" },
                    "item1": { "__typename": "Issue", "title": "Closed issue", "issueState": "CLOSED" },
                    "item2": {
                        "__typename": "PullRequest",
                        "title": "Open PR",
                        "pullRequestState": "OPEN",
                        "isDraft": false,
                    },
                    "item3": {
                        "__typename": "PullRequest",
                        "title": "Draft PR",
                        "pullRequestState": "OPEN",
                        "isDraft": true,
                    },
                    "item4": {
                        "__typename": "PullRequest",
                        "title": "Merged PR",
                        "pullRequestState": "MERGED",
                        "isDraft": false,
                    },
                    "item5": {
                        "__typename": "PullRequest",
                        "title": "Closed draft PR",
                        "pullRequestState": "CLOSED",
                        "isDraft": true,
                    },
                    "item6": null,
                    "item7": null,
                },
            },
            "errors": [
                { "type": "NOT_FOUND", "path": ["repo0"], "message": "no repository" },
                { "type": "FORBIDDEN", "path": ["repo1"], "message": "forbidden" },
                { "type": "NOT_FOUND", "path": ["repo2", "item6"], "message": "no number" },
                { "type": "INTERNAL", "path": ["repo2", "item7"], "message": "broken" },
            ],
        }))
        .await;
        let mut queries = (1..=8)
            .map(|number| query("sample", number))
            .collect::<Vec<_>>();
        queries.extend([query("missing", 9), query("private", 10)]);

        assert_eq!(
            mock.client()
                .get_issues_or_pull_requests_batch(&queries)
                .await
                .unwrap(),
            HashMap::from([
                (
                    query("sample", 1),
                    found(IssueOrPrKind::Issue, "Open issue", IssueOrPrState::Open),
                ),
                (
                    query("sample", 2),
                    found(IssueOrPrKind::Issue, "Closed issue", IssueOrPrState::Closed),
                ),
                (
                    query("sample", 3),
                    found(IssueOrPrKind::PullRequest, "Open PR", IssueOrPrState::Open),
                ),
                (
                    query("sample", 4),
                    found(
                        IssueOrPrKind::PullRequest,
                        "Draft PR",
                        IssueOrPrState::Draft
                    ),
                ),
                (
                    query("sample", 5),
                    found(
                        IssueOrPrKind::PullRequest,
                        "Merged PR",
                        IssueOrPrState::Merged
                    ),
                ),
                (
                    query("sample", 6),
                    found(
                        IssueOrPrKind::PullRequest,
                        "Closed draft PR",
                        IssueOrPrState::Closed,
                    ),
                ),
                (query("sample", 7), None),
                (query("missing", 9), None),
            ]),
        );
    }
}
