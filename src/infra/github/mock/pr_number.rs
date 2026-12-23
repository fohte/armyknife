use serde_json::json;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, ResponseTemplate};

use super::GitHubMockServer;

impl GitHubMockServer {
    pub async fn graphql_pull_request_by_number_with_ci(&self, pull_request: serde_json::Value) {
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("pullRequest(number:"))
            .and(body_string_contains("statusCheckRollup { state }"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "repo0": {
                        "item0": pull_request
                    }
                }
            })))
            .mount(&self.server)
            .await;
    }

    /// Mock a batched `issueOrPullRequest` lookup with the given response body.
    pub async fn graphql_issues_or_pull_requests(&self, response: serde_json::Value) {
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("issueOrPullRequest(number:"))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .mount(&self.server)
            .await;
    }

    /// Like `graphql_issues_or_pull_requests`, but answers only a query that
    /// leaves out the reviews of those without write access.
    pub async fn graphql_writer_reviews(&self, response: serde_json::Value) {
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains(
                "latestOpinionatedReviews(first: 100, writersOnly: true)",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .mount(&self.server)
            .await;
    }

    /// Mock numbered pull requests with partial data and per-alias errors.
    pub async fn graphql_pull_requests_by_number_with_ci(
        &self,
        pull_requests: Vec<Option<serde_json::Value>>,
        missing_indexes: &[usize],
    ) {
        let pull_request_data = pull_requests
            .into_iter()
            .enumerate()
            .map(|(index, pull_request)| {
                (
                    format!("item{index}"),
                    pull_request.unwrap_or(serde_json::Value::Null),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        let errors = missing_indexes
            .iter()
            .map(|index| {
                json!({
                    "message": "Could not resolve pull request",
                    "path": ["repo0", format!("item{index}")],
                })
            })
            .collect::<Vec<_>>();

        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("pullRequest(number:"))
            .and(body_string_contains("statusCheckRollup { state }"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": { "repo0": pull_request_data },
                "errors": errors,
            })))
            .mount(&self.server)
            .await;
    }
}
