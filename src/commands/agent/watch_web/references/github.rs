//! GitHub issues and pull requests referred to as `<owner>/<repo>#<number>`.

use std::collections::HashMap;
use std::time::Duration;

use serde::Serialize;

use crate::infra::github::{GitHubClient, IssueOrPr, PrNumberQuery};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct GithubReference {
    reference: String,
    #[serde(flatten)]
    item: IssueOrPr,
}

/// A reference that does not exist maps to `None`, and one GitHub cannot answer for is left
/// out.
pub(super) async fn fetch(references: Vec<String>) -> HashMap<String, Option<GithubReference>> {
    let answers = tokio::time::timeout(TIMEOUT, async {
        let client = tokio::task::spawn_blocking(GitHubClient::get).await??;
        look_up(client, &references).await
    })
    .await
    .map_err(anyhow::Error::from)
    .and_then(|answers| answers);
    answers.unwrap_or_else(|error| {
        tracing::warn!(%error, "failed to look up referenced GitHub issues and pull requests");
        HashMap::new()
    })
}

async fn look_up(
    client: &GitHubClient,
    references: &[String],
) -> anyhow::Result<HashMap<String, Option<GithubReference>>> {
    let parsed = references
        .iter()
        .map(|reference| (reference, parse(reference)))
        .collect::<Vec<_>>();
    let queries = parsed
        .iter()
        .filter_map(|(_, query)| query.clone())
        .collect::<Vec<_>>();
    let items = client.get_issues_or_pull_requests_batch(&queries).await?;

    Ok(parsed
        .into_iter()
        .filter_map(|(reference, query)| {
            let item = match query {
                Some(query) => items.get(&query)?.clone(),
                None => None,
            };
            let answer = item.map(|item| GithubReference {
                reference: reference.clone(),
                item,
            });
            Some((reference.clone(), answer))
        })
        .collect())
}

/// Returns `None` for what cannot name an issue or pull request.
fn parse(reference: &str) -> Option<PrNumberQuery> {
    let (name, number) = reference.split_once('#')?;
    let (owner, repo) = name.split_once('/')?;
    // GraphQL takes the number as a 32-bit `Int`, and rejects the whole query above it.
    let number = u64::try_from(number.parse::<i32>().ok()?).ok()?;
    Some(PrNumberQuery {
        owner: owner.to_string(),
        repo: repo.to_string(),
        number,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::infra::github::GitHubMockServer;

    #[tokio::test]
    async fn answers_each_reference_that_github_can_answer_for() {
        let mock = GitHubMockServer::start().await;
        // Repositories are aliased in name order: private, sample.
        mock.graphql_issues_or_pull_requests(json!({
            "data": {
                "repo0": null,
                "repo1": {
                    "item0": {
                        "__typename": "PullRequest",
                        "title": "Add a sample feature",
                        "pullRequestState": "OPEN",
                        "isDraft": true,
                    },
                    "item1": null,
                },
            },
            "errors": [
                { "type": "FORBIDDEN", "path": ["repo0"], "message": "forbidden" },
                { "type": "NOT_FOUND", "path": ["repo1", "item1"], "message": "no number" },
            ],
        }))
        .await;
        let references = [
            "example-org/sample#1",
            "example-org/sample#2",
            "example-org/private#3",
            "example-org/sample#9999999999",
        ]
        .map(str::to_string);

        assert_eq!(
            serde_json::to_value(look_up(&mock.client(), &references).await.unwrap()).unwrap(),
            json!({
                "example-org/sample#1": {
                    "reference": "example-org/sample#1",
                    "kind": "pull_request",
                    "title": "Add a sample feature",
                    "state": "draft",
                },
                "example-org/sample#2": null,
                "example-org/sample#9999999999": null,
            }),
        );
    }
}
