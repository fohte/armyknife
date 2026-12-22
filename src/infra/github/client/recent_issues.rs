use indoc::indoc;
use serde::Deserialize;

use super::{GitHubClient, Result};

/// Issue fields returned by the create retry candidate query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecentCreatedIssue {
    pub(crate) number: i64,
    pub(crate) title: String,
    pub(crate) body: Option<String>,
    pub(crate) created_at: chrono::DateTime<chrono::Utc>,
    pub(crate) viewer_did_author: bool,
}

impl GitHubClient {
    /// List up to 100 recent issue candidates; callers must check author and creation time.
    pub(crate) async fn recent_issues_for_create_retry(
        &self,
        owner: &str,
        repo: &str,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<RecentCreatedIssue>> {
        #[derive(Debug, Deserialize)]
        struct Data {
            repository: Repository,
        }

        #[derive(Debug, Deserialize)]
        struct Repository {
            issues: Issues,
        }

        #[derive(Debug, Deserialize)]
        struct Issues {
            nodes: Vec<RecentCreatedIssue>,
        }

        const QUERY: &str = indoc! {"
            query($owner: String!, $repo: String!, $since: DateTime!) {
                repository(owner: $owner, name: $repo) {
                    issues(first: 100, orderBy: {field: CREATED_AT, direction: DESC}, filterBy: {since: $since}) {
                        nodes {
                            number
                            title
                            body
                            createdAt
                            viewerDidAuthor
                        }
                    }
                }
            }
        "};

        let data: Data = self
            .graphql(
                QUERY,
                serde_json::json!({
                    "owner": owner,
                    "repo": repo,
                    "since": since.to_rfc3339(),
                }),
            )
            .await?;

        Ok(data.repository.issues.nodes)
    }
}
