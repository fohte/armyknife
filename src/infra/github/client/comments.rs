use indoc::indoc;
use serde::Deserialize;

use super::{GitHubClient, Result};

#[derive(Debug, Deserialize)]
struct GetCommentsData {
    repository: RepositoryData,
}

#[derive(Debug, Deserialize)]
struct RepositoryData {
    issue: IssueData,
}

#[derive(Debug, Deserialize)]
struct IssueData {
    comments: CommentsConnection,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentsConnection {
    nodes: Vec<GraphQLComment>,
    page_info: PageInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQLComment {
    id: String,
    database_id: i64,
    author: Option<GraphQLAuthor>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
    body: String,
}

#[derive(Debug, Deserialize)]
struct GraphQLAuthor {
    login: String,
}

const GET_COMMENTS_QUERY: &str = indoc! {"
    query($owner: String!, $repo: String!, $number: Int!, $cursor: String) {
        repository(owner: $owner, name: $repo) {
            issue(number: $number) {
                comments(first: 100, after: $cursor) {
                    nodes {
                        id
                        databaseId
                        author { login }
                        createdAt
                        updatedAt
                        body
                    }
                    pageInfo {
                        hasNextPage
                        endCursor
                    }
                }
            }
        }
    }
"};

impl GitHubClient {
    /// Get every issue comment in GitHub's oldest-first connection order.
    pub async fn get_comments(
        &self,
        owner: &str,
        repo: &str,
        issue_number: u64,
    ) -> Result<Vec<crate::commands::gh::issue_agent::models::Comment>> {
        let mut comments = Vec::new();
        let mut cursor: Option<String> = None;

        loop {
            let variables = serde_json::json!({
                "owner": owner,
                "repo": repo,
                "number": issue_number as i64,
                "cursor": cursor,
            });

            let response: GetCommentsData = self.graphql(GET_COMMENTS_QUERY, variables).await?;
            let connection = response.repository.issue.comments;

            comments.extend(connection.nodes.into_iter().map(|comment| {
                crate::commands::gh::issue_agent::models::Comment {
                    id: comment.id,
                    database_id: comment.database_id,
                    author: comment.author.map(|author| {
                        crate::commands::gh::issue_agent::models::Author {
                            login: author.login,
                        }
                    }),
                    created_at: comment.created_at,
                    updated_at: comment.updated_at,
                    body: comment.body,
                }
            }));

            if !connection.page_info.has_next_page {
                break;
            }
            cursor = Some(connection.page_info.end_cursor.ok_or_else(|| {
                anyhow::anyhow!(
                    "GitHub returned hasNextPage without an endCursor for issue comments"
                )
            })?);
        }

        Ok(comments)
    }
}

#[cfg(test)]
mod tests {
    use crate::infra::github::{GitHubMockServer, RemoteComment};

    #[tokio::test]
    async fn get_comments_returns_all_pages_in_order_using_the_previous_cursor() {
        let mock = GitHubMockServer::start().await;
        let ids: Vec<_> = (0..101)
            .map(|index| format!("IC_comment_{index}"))
            .collect();
        let remote_comments: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| RemoteComment {
                id,
                database_id: index as i64,
                author: "testuser",
                body: "Comment body",
            })
            .collect();
        mock.repo("owner", "repo")
            .graphql_comments(&remote_comments)
            .await;

        let comments = mock
            .client()
            .get_comments("owner", "repo", 123)
            .await
            .unwrap();
        let actual: Vec<_> = comments
            .into_iter()
            .map(|comment| {
                (
                    comment.id,
                    comment.database_id,
                    comment.author.map(|author| author.login),
                    comment.body,
                )
            })
            .collect();
        let expected: Vec<_> = ids
            .into_iter()
            .enumerate()
            .map(|(index, id)| {
                (
                    id,
                    index as i64,
                    Some("testuser".to_string()),
                    "Comment body".to_string(),
                )
            })
            .collect();

        assert_eq!(actual, expected);
        assert_eq!(mock.received_requests().await.len(), 2);
    }
}
