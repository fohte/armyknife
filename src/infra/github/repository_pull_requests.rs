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
    pub is_draft: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct PullRequestRepository {
    pull_requests: PullRequestConnection,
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
    is_draft: bool,
    updated_at: DateTime<Utc>,
    head_repository: Option<HeadRepository>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadRepository {
    name_with_owner: String,
}

const LIST_OPEN_PULL_REQUESTS_QUERY: &str = r#"
query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    pullRequests(first: 100, states: [OPEN], orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes {
        number
        title
        headRefName
        isDraft
        updatedAt
        headRepository {
          nameWithOwner
        }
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
        let response: PullRequestRepository = self
            .graphql(
                LIST_OPEN_PULL_REQUESTS_QUERY,
                serde_json::json!({ "owner": owner, "name": repo }),
            )
            .await?;
        let expected_repository = format!("{owner}/{repo}");
        let mut pull_requests = response
            .pull_requests
            .nodes
            .into_iter()
            .filter(|pull_request| {
                pull_request.head_repository.as_ref().is_some_and(|head| {
                    head.name_with_owner
                        .eq_ignore_ascii_case(&expected_repository)
                })
            })
            .map(|pull_request| OpenPullRequest {
                number: pull_request.number,
                title: pull_request.title,
                branch: pull_request.head_ref_name,
                is_draft: pull_request.is_draft,
                updated_at: pull_request.updated_at,
            })
            .collect::<Vec<_>>();
        pull_requests.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
        pull_requests.truncate(100);
        Ok(pull_requests)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{body_string_contains, method, path};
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
            .and(body_string_contains("field: UPDATED_AT"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "repository": {
                        "pullRequests": {
                            "nodes": [
                                {
                                    "number": 12,
                                    "title": "Sample change",
                                    "headRefName": "topic-a",
                                    "isDraft": false,
                                    "updatedAt": "2026-01-02T03:04:05Z",
                                    "headRepository": { "nameWithOwner": "sample-owner/sample-repo" }
                                },
                                {
                                    "number": 13,
                                    "title": "Sample fork change",
                                    "headRefName": "topic-b",
                                    "isDraft": true,
                                    "updatedAt": "2026-01-01T03:04:05Z",
                                    "headRepository": { "nameWithOwner": "contributor/sample-repo" }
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
            vec![OpenPullRequest {
                number: 12,
                title: "Sample change".to_owned(),
                branch: "topic-a".to_owned(),
                is_draft: false,
                updated_at: "2026-01-02T03:04:05Z".parse().unwrap(),
            }],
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
