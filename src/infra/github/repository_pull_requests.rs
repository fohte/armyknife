use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::client::GitHubClient;
use super::error::Result;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenPullRequest {
    pub number: u64,
    pub title: String,
    pub branch: String,
    pub url: String,
    pub is_draft: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestRepository {
    pull_requests: PullRequestConnection,
}

#[derive(Debug, Deserialize)]
struct PullRequestData {
    repository: PullRequestRepository,
}

#[derive(Debug, Deserialize)]
struct PullRequestConnection {
    nodes: Vec<PullRequestNode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestNode {
    number: u64,
    title: String,
    head_ref_name: String,
    url: String,
    is_draft: bool,
    updated_at: DateTime<Utc>,
    is_cross_repository: bool,
}

const LIST_OPEN_PULL_REQUESTS_QUERY: &str = r#"
query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    pullRequests(first: 100, states: [OPEN], orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes {
        number
        title
        headRefName
        url
        isDraft
        updatedAt
        isCrossRepository
      }
    }
  }
}
"#;

impl GitHubClient {
    /// List up to 100 open pull requests, excluding heads from other repositories.
    pub async fn list_open_pull_requests(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<Vec<OpenPullRequest>> {
        let response: PullRequestData = self
            .graphql(
                LIST_OPEN_PULL_REQUESTS_QUERY,
                serde_json::json!({ "owner": owner, "name": repo }),
            )
            .await?;
        let pull_requests = response
            .repository
            .pull_requests
            .nodes
            .into_iter()
            .filter(|pull_request| !pull_request.is_cross_repository)
            .map(|pull_request| OpenPullRequest {
                number: pull_request.number,
                title: pull_request.title,
                branch: pull_request.head_ref_name,
                url: pull_request.url,
                is_draft: pull_request.is_draft,
                updated_at: pull_request.updated_at,
            })
            .collect::<Vec<_>>();
        Ok(pull_requests)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::infra::github::GitHubClient;

    #[tokio::test]
    async fn lists_open_pull_requests_without_fork_heads() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("pullRequests(first: 100"))
            .and(body_string_contains("states: [OPEN]"))
            .and(body_string_contains(
                "orderBy: {field: UPDATED_AT, direction: DESC}",
            ))
            .and(body_partial_json(json!({
                "variables": {
                    "owner": "sample-owner",
                    "name": "sample-repo",
                },
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "repository": {
                        "pullRequests": {
                            "nodes": [
                                {
                                    "number": 14,
                                    "title": "Recent sample change",
                                    "headRefName": "topic-b",
                                    "url": "https://github.com/sample-owner/sample-repo/pull/14",
                                    "isDraft": true,
                                    "updatedAt": "2026-01-03T03:04:05Z",
                                    "isCrossRepository": false
                                },
                                {
                                    "number": 12,
                                    "title": "Sample change",
                                    "headRefName": "topic-a",
                                    "url": "https://github.com/sample-owner/sample-repo/pull/12",
                                    "isDraft": false,
                                    "updatedAt": "2026-01-02T03:04:05Z",
                                    "isCrossRepository": false
                                },
                                {
                                    "number": 13,
                                    "title": "Sample fork change",
                                    "headRefName": "topic-b",
                                    "url": "https://github.com/other-owner/sample-repo/pull/13",
                                    "isDraft": true,
                                    "updatedAt": "2026-01-01T03:04:05Z",
                                    "isCrossRepository": true
                                }
                            ]
                        }
                    }
                }
            })))
            .mount(&server)
            .await;
        let client = GitHubClient::with_base_url(&server.uri(), "fixture-token").unwrap();

        let pull_requests = client
            .list_open_pull_requests("sample-owner", "sample-repo")
            .await
            .unwrap();

        assert_eq!(
            pull_requests,
            vec![
                OpenPullRequest {
                    number: 14,
                    title: "Recent sample change".to_owned(),
                    branch: "topic-b".to_owned(),
                    url: "https://github.com/sample-owner/sample-repo/pull/14".to_owned(),
                    is_draft: true,
                    updated_at: "2026-01-03T03:04:05Z".parse().unwrap(),
                },
                OpenPullRequest {
                    number: 12,
                    title: "Sample change".to_owned(),
                    branch: "topic-a".to_owned(),
                    url: "https://github.com/sample-owner/sample-repo/pull/12".to_owned(),
                    is_draft: false,
                    updated_at: "2026-01-02T03:04:05Z".parse().unwrap(),
                },
            ],
        );
    }

    #[tokio::test]
    async fn returns_github_errors_without_empty_success() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .respond_with(ResponseTemplate::new(502).set_body_json(json!({
                "message": "upstream unavailable"
            })))
            .mount(&server)
            .await;
        let client = GitHubClient::with_base_url(&server.uri(), "fixture-token").unwrap();

        assert!(
            client
                .list_open_pull_requests("sample-owner", "sample-repo")
                .await
                .is_err()
        );
    }
}
