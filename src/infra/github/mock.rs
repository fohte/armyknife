//! wiremock-based GitHub mock server for testing.
//!
//! Provides `GitHubMockServer` for HTTP-level mocking of GitHub API calls.
//! This is used across all tests that need to interact with GitHub APIs.
//!
//! # Usage
//!
//! Use the builder pattern via `mock.repo(owner, repo)` for a fluent API:
//!
//! ```ignore
//! let mock = GitHubMockServer::start().await;
//! let ctx = mock.repo("owner", "repo");
//!
//! // Issue operations
//! ctx.issue(123).get().await;
//! ctx.issue(123).title("Custom").body("Body").get().await;
//! ctx.issue(123).get_not_found().await;
//! ctx.issue(123).update().await;
//! ctx.issue(123).add_labels().await;
//! ctx.issue(123).remove_label("bug").await;
//!
//! // Comment operations
//! ctx.issue(123).create_comment().await;
//! ctx.comment().update().await;
//! ctx.comment().delete().await;
//! ctx.graphql_comments(&[]).await;
//!
//! // Repository operations
//! ctx.repo_info().get().await;
//! ctx.repo_info().private(true).default_branch("develop").get().await;
//!
//! // Pull request operations
//! ctx.pull_request(1).create().await;
//!
//! // User operations (server-level, not repo-scoped)
//! mock.current_user("testuser").await;
//! ```

use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use wiremock::matchers::{body_json, body_string_contains, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod pr_number;
mod reply_review;

use super::client::GitHubClient;

/// Create a mock user JSON object for GitHub API Author model.
fn mock_user(login: &str) -> serde_json::Value {
    json!({
        "login": login,
        "id": 1,
        "node_id": "U_test",
        "avatar_url": "https://avatars.githubusercontent.com/u/1",
        "gravatar_id": "",
        "url": format!("https://api.github.com/users/{}", login),
        "html_url": format!("https://github.com/{}", login),
        "followers_url": format!("https://api.github.com/users/{}/followers", login),
        "following_url": format!("https://api.github.com/users/{}/following{{/other_user}}", login),
        "gists_url": format!("https://api.github.com/users/{}/gists{{/gist_id}}", login),
        "starred_url": format!("https://api.github.com/users/{}/starred{{/owner}}{{/repo}}", login),
        "subscriptions_url": format!("https://api.github.com/users/{}/subscriptions", login),
        "organizations_url": format!("https://api.github.com/users/{}/orgs", login),
        "repos_url": format!("https://api.github.com/users/{}/repos", login),
        "events_url": format!("https://api.github.com/users/{}/events{{/privacy}}", login),
        "received_events_url": format!("https://api.github.com/users/{}/received_events", login),
        "type": "User",
        "site_admin": false
    })
}

/// Create a mock label JSON object for GitHub API Label model.
fn mock_label(name: &str) -> serde_json::Value {
    json!({
        "id": 1,
        "node_id": "LA_test",
        "url": format!("https://api.github.com/repos/owner/repo/labels/{}", name),
        "name": name,
        "color": "d73a4a",
        "default": false
    })
}

/// Create a mock comment JSON object for GitHub API Comment model.
fn mock_comment(
    owner: &str,
    repo: &str,
    issue_number: u64,
    comment_id: u64,
    node_id: &str,
    author: &str,
    body: &str,
) -> serde_json::Value {
    json!({
        "id": comment_id,
        "node_id": node_id,
        "url": format!("https://api.github.com/repos/{}/{}/issues/comments/{}", owner, repo, comment_id),
        "html_url": format!("https://github.com/{}/{}/issues/{}#issuecomment-{}", owner, repo, issue_number, comment_id),
        "body": body,
        "author_association": "OWNER",
        "user": mock_user(author),
        "created_at": "2024-01-02T00:00:00Z"
    })
}

/// Create a mock issue JSON object for GitHub API Issue model.
fn mock_issue(
    owner: &str,
    repo: &str,
    issue_number: u64,
    title: &str,
    body: &str,
    updated_at: &str,
) -> serde_json::Value {
    mock_issue_with_labels(owner, repo, issue_number, title, body, updated_at, &["bug"])
}

fn mock_issue_with_labels(
    owner: &str,
    repo: &str,
    issue_number: u64,
    title: &str,
    body: &str,
    updated_at: &str,
    labels: &[&str],
) -> serde_json::Value {
    let mock_labels: Vec<_> = labels.iter().map(|l| mock_label(l)).collect();
    json!({
        "id": 1,
        "node_id": "I_test",
        "url": format!("https://api.github.com/repos/{}/{}/issues/{}", owner, repo, issue_number),
        "repository_url": format!("https://api.github.com/repos/{}/{}", owner, repo),
        "labels_url": format!("https://api.github.com/repos/{}/{}/issues/{}/labels{{/name}}", owner, repo, issue_number),
        "comments_url": format!("https://api.github.com/repos/{}/{}/issues/{}/comments", owner, repo, issue_number),
        "events_url": format!("https://api.github.com/repos/{}/{}/issues/{}/events", owner, repo, issue_number),
        "html_url": format!("https://github.com/{}/{}/issues/{}", owner, repo, issue_number),
        "number": issue_number,
        "state": "open",
        "title": title,
        "body": body,
        "user": mock_user("testuser"),
        "labels": mock_labels,
        "assignees": [],
        "author_association": "OWNER",
        "milestone": null,
        "locked": false,
        "comments": 0,
        "created_at": "2024-01-01T00:00:00Z",
        "updated_at": updated_at
    })
}

/// Create a mock issue JSON object with a specific internal ID.
/// Used for get_issue_id endpoint testing.
fn mock_issue_with_id(
    owner: &str,
    repo: &str,
    issue_number: u64,
    issue_id: u64,
) -> serde_json::Value {
    let mut issue = mock_issue(
        owner,
        repo,
        issue_number,
        "Test Issue",
        "Test body",
        "2024-01-02T00:00:00Z",
    );
    issue["id"] = json!(issue_id);
    issue
}

/// Create a mock repository JSON object for GitHub API Repository model.
fn mock_repository(
    owner: &str,
    repo: &str,
    is_private: bool,
    default_branch: &str,
) -> serde_json::Value {
    json!({
        "id": 1,
        "node_id": "R_test",
        "name": repo,
        "full_name": format!("{}/{}", owner, repo),
        "private": is_private,
        "owner": mock_user(owner),
        "html_url": format!("https://github.com/{}/{}", owner, repo),
        "description": "Test repository",
        "fork": false,
        "url": format!("https://api.github.com/repos/{}/{}", owner, repo),
        "created_at": "2024-01-01T00:00:00Z",
        "updated_at": "2024-01-01T00:00:00Z",
        "pushed_at": "2024-01-01T00:00:00Z",
        "default_branch": default_branch
    })
}

/// Create a mock pull request JSON object for GitHub API PullRequest model.
fn mock_pull_request(
    owner: &str,
    repo: &str,
    pr_number: u64,
    title: &str,
    body: &str,
    head: &str,
) -> serde_json::Value {
    json!({
        "id": 1,
        "node_id": "PR_test",
        "number": pr_number,
        "state": "open",
        "locked": false,
        "title": title,
        "body": body,
        "user": mock_user("testuser"),
        "url": format!("https://api.github.com/repos/{}/{}/pulls/{}", owner, repo, pr_number),
        "html_url": format!("https://github.com/{}/{}/pull/{}", owner, repo, pr_number),
        "diff_url": format!("https://github.com/{}/{}/pull/{}.diff", owner, repo, pr_number),
        "patch_url": format!("https://github.com/{}/{}/pull/{}.patch", owner, repo, pr_number),
        "issue_url": format!("https://api.github.com/repos/{}/{}/issues/{}", owner, repo, pr_number),
        "commits_url": format!("https://api.github.com/repos/{}/{}/pulls/{}/commits", owner, repo, pr_number),
        "review_comments_url": format!("https://api.github.com/repos/{}/{}/pulls/{}/comments", owner, repo, pr_number),
        "review_comment_url": format!("https://api.github.com/repos/{}/{}/pulls/comments{{/number}}", owner, repo),
        "comments_url": format!("https://api.github.com/repos/{}/{}/issues/{}/comments", owner, repo, pr_number),
        "statuses_url": format!("https://api.github.com/repos/{}/{}/statuses/abc123", owner, repo),
        "created_at": "2024-01-01T00:00:00Z",
        "updated_at": "2024-01-01T00:00:00Z",
        "head": {
            "label": format!("{}:{}", owner, head),
            "ref": head,
            "sha": "abc123",
            "repo": { "full_name": format!("{owner}/{repo}") }
        },
        "base": {
            "label": format!("{}:main", owner),
            "ref": "main",
            "sha": "def456"
        }
    })
}

fn mock_pull_request_with_base(
    owner: &str,
    repo: &str,
    pr_number: u64,
    title: &str,
    body: &str,
    head: &str,
    base_branch: &str,
) -> serde_json::Value {
    let mut pull_request = mock_pull_request(owner, repo, pr_number, title, body, head);
    pull_request["base"]["ref"] = json!(base_branch);
    pull_request
}

/// Remote sub-issue definition for test setup.
#[derive(Clone)]
pub struct RemoteSubIssue<'a> {
    pub id: u64,
    pub number: i64,
    pub owner: &'a str,
    pub repo: &'a str,
}

/// A repository issue returned by the create retry reconciliation query.
#[derive(Clone)]
pub struct RemoteCreatedIssue<'a> {
    pub number: i64,
    pub title: &'a str,
    pub body: &'a str,
    pub created_at: &'a str,
    pub viewer_did_author: bool,
}

/// Remote comment definition for test setup.
#[derive(Clone)]
pub struct RemoteComment<'a> {
    pub id: &'a str,
    pub database_id: i64,
    pub author: &'a str,
    pub body: &'a str,
}

/// Remote timeline event definition for test setup.
///
/// Represents various timeline events that can occur on a GitHub issue.
#[derive(Clone)]
pub enum RemoteTimelineEvent<'a> {
    /// Reference from another issue or PR.
    CrossReferenced {
        actor: &'a str,
        created_at: &'a str,
        /// "Issue" or "PullRequest"
        source_type: &'a str,
        source_number: i64,
        source_title: &'a str,
        source_repo_owner: &'a str,
        source_repo_name: &'a str,
        will_close_target: bool,
    },
    /// Label added to the issue.
    Labeled {
        actor: &'a str,
        created_at: &'a str,
        label: &'a str,
    },
    /// Label removed from the issue.
    Unlabeled {
        actor: &'a str,
        created_at: &'a str,
        label: &'a str,
    },
    /// User assigned to the issue.
    Assigned {
        actor: &'a str,
        created_at: &'a str,
        assignee: &'a str,
    },
    /// User unassigned from the issue.
    Unassigned {
        actor: &'a str,
        created_at: &'a str,
        assignee: &'a str,
    },
    /// Issue was closed.
    Closed { actor: &'a str, created_at: &'a str },
    /// Issue was reopened.
    Reopened { actor: &'a str, created_at: &'a str },
}

impl<'a> RemoteTimelineEvent<'a> {
    /// Convert to GraphQL JSON response format.
    fn to_graphql_json(&self) -> serde_json::Value {
        match self {
            RemoteTimelineEvent::CrossReferenced {
                actor,
                created_at,
                source_type,
                source_number,
                source_title,
                source_repo_owner,
                source_repo_name,
                will_close_target,
            } => json!({
                "__typename": "CrossReferencedEvent",
                "createdAt": created_at,
                "actor": {"login": actor},
                "willCloseTarget": will_close_target,
                "source": {
                    "__typename": source_type,
                    "number": source_number,
                    "title": source_title,
                    "repository": {
                        "name": source_repo_name,
                        "owner": {"login": source_repo_owner}
                    }
                }
            }),
            RemoteTimelineEvent::Labeled {
                actor,
                created_at,
                label,
            } => json!({
                "__typename": "LabeledEvent",
                "createdAt": created_at,
                "actor": {"login": actor},
                "label": {"name": label}
            }),
            RemoteTimelineEvent::Unlabeled {
                actor,
                created_at,
                label,
            } => json!({
                "__typename": "UnlabeledEvent",
                "createdAt": created_at,
                "actor": {"login": actor},
                "label": {"name": label}
            }),
            RemoteTimelineEvent::Assigned {
                actor,
                created_at,
                assignee,
            } => json!({
                "__typename": "AssignedEvent",
                "createdAt": created_at,
                "actor": {"login": actor},
                "assignee": {"login": assignee}
            }),
            RemoteTimelineEvent::Unassigned {
                actor,
                created_at,
                assignee,
            } => json!({
                "__typename": "UnassignedEvent",
                "createdAt": created_at,
                "actor": {"login": actor},
                "assignee": {"login": assignee}
            }),
            RemoteTimelineEvent::Closed { actor, created_at } => json!({
                "__typename": "ClosedEvent",
                "createdAt": created_at,
                "actor": {"login": actor}
            }),
            RemoteTimelineEvent::Reopened { actor, created_at } => json!({
                "__typename": "ReopenedEvent",
                "createdAt": created_at,
                "actor": {"login": actor}
            }),
        }
    }
}

/// wiremock-based GitHub mock server for testing.
///
/// This provides HTTP-level mocking for GitHub API endpoints, allowing tests
/// to verify actual HTTP requests rather than mocking at the trait level.
pub struct GitHubMockServer {
    server: MockServer,
}

impl GitHubMockServer {
    /// Start a new mock server.
    pub async fn start() -> Self {
        Self {
            server: MockServer::start().await,
        }
    }

    /// Get a GitHubClient configured to use this mock server.
    pub fn client(&self) -> GitHubClient {
        GitHubClient::with_base_url(&self.server.uri(), "test-token").unwrap()
    }

    #[cfg(test)]
    pub async fn received_requests(&self) -> Vec<wiremock::Request> {
        self.server
            .received_requests()
            .await
            .expect("mock server is available")
    }

    /// Create a repository context for building mocks.
    ///
    /// This is the preferred way to set up mocks. Example:
    /// ```ignore
    /// let ctx = mock.repo("owner", "repo");
    /// ctx.issue(123).title("Title").get().await;
    /// ```
    pub fn repo<'a>(&'a self, owner: &'a str, repo: &'a str) -> MockRepoContext<'a> {
        MockRepoContext {
            server: &self.server,
            owner,
            repo,
        }
    }

    /// Mock a one-branch GraphQL pull request query.
    pub async fn graphql_batch_pull_request(&self, pull_request: serde_json::Value) {
        self.mount_graphql_batch_pull_request(pull_request, false)
            .await;
    }

    /// Mock a batched pull request query that also requests the latest CI state.
    pub async fn graphql_batch_pull_request_with_ci(&self, pull_request: serde_json::Value) {
        self.mount_graphql_batch_pull_request(pull_request, true)
            .await;
    }

    /// Mock the recent repository issues query used after an ambiguous create response.
    pub async fn graphql_recent_created_issues(&self, issues: &[RemoteCreatedIssue<'_>]) {
        let nodes: Vec<serde_json::Value> = issues
            .iter()
            .map(|issue| {
                json!({
                    "number": issue.number,
                    "title": issue.title,
                    "body": issue.body,
                    "createdAt": issue.created_at,
                    "viewerDidAuthor": issue.viewer_did_author,
                })
            })
            .collect();

        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("viewerDidAuthor"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": { "repository": { "issues": { "nodes": nodes } } }
            })))
            .mount(&self.server)
            .await;
    }

    /// Mock a GraphQL failure for recent issue reconciliation.
    pub async fn graphql_recent_created_issues_error(&self) {
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("viewerDidAuthor"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "errors": [{ "message": "query failed" }]
            })))
            .mount(&self.server)
            .await;
    }

    async fn mount_graphql_batch_pull_request(
        &self,
        pull_request: serde_json::Value,
        require_ci: bool,
    ) {
        let mut mock = Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("number title state url mergedAt"));
        if require_ci {
            mock = mock.and(body_string_contains("statusCheckRollup { state "));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "repo0": {
                    "branch0": {
                        "nodes": [pull_request]
                    }
                }
            }
        })))
        .mount(&self.server)
        .await;
    }

    /// Mock GET /user for current user.
    pub async fn current_user(&self, login: &str) {
        Mock::given(method("GET"))
            .and(path("/user"))
            .respond_with(ResponseTemplate::new(200).set_body_json(mock_user(login)))
            .mount(&self.server)
            .await;
    }
}

// ============ Builder Pattern API ============

/// Repository context for building mocks.
///
/// Created via `GitHubMockServer::repo()`. Provides builders for various
/// GitHub API endpoints scoped to a specific repository.
pub struct MockRepoContext<'a> {
    server: &'a MockServer,
    owner: &'a str,
    repo: &'a str,
}

impl<'a> MockRepoContext<'a> {
    /// Create an issue mock builder.
    pub fn issue(&self, number: u64) -> MockIssueBuilder<'_> {
        MockIssueBuilder {
            server: self.server,
            owner: self.owner,
            repo: self.repo,
            number,
            title: "Test Issue",
            body: "Test body",
            updated_at: "2024-01-02T00:00:00Z",
            labels: vec!["bug"],
            assignees: Vec::new(),
            last_edited_at: None,
        }
    }

    /// Create a comment mock builder (for update/delete operations).
    pub fn comment(&self) -> MockCommentBuilder<'_> {
        MockCommentBuilder {
            server: self.server,
            owner: self.owner,
            repo: self.repo,
        }
    }

    /// Mock REST endpoint for listing sub-issues (returns empty list by default).
    pub async fn sub_issues_empty(&self, issue_number: u64) {
        self.sub_issues(issue_number, &[]).await;
    }

    /// Resolve frontmatter milestone titles to repository-specific numbers in push tests.
    pub async fn milestones(&self, milestones: &[(&str, u64)]) {
        let body = milestones
            .iter()
            .map(|(title, number)| json!({ "title": title, "number": number }))
            .collect::<Vec<_>>();
        Mock::given(method("GET"))
            .and(path(format!(
                "/repos/{}/{}/milestones",
                self.owner, self.repo
            )))
            .and(query_param("state", "all"))
            .and(query_param("per_page", "100"))
            .and(query_param("page", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(self.server)
            .await;
    }

    /// Mock one page of repository labels.
    pub async fn repository_labels_page(&self, page: usize, labels: &[&str]) {
        let body = labels
            .iter()
            .map(|name| json!({ "name": name }))
            .collect::<Vec<_>>();
        Mock::given(method("GET"))
            .and(path(format!("/repos/{}/{}/labels", self.owner, self.repo)))
            .and(query_param("per_page", "100"))
            .and(query_param("page", page.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(self.server)
            .await;
    }

    /// Mock REST endpoint for listing sub-issues with specified data.
    pub async fn sub_issues(&self, issue_number: u64, sub_issues: &[RemoteSubIssue<'_>]) {
        let body: Vec<serde_json::Value> = sub_issues
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "number": s.number,
                    "repository_url": format!(
                        "https://api.github.com/repos/{}/{}",
                        s.owner, s.repo
                    )
                })
            })
            .collect();

        Mock::given(method("GET"))
            .and(path(format!(
                "/repos/{}/{}/issues/{}/sub_issues",
                self.owner, self.repo, issue_number
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!(body)))
            .mount(self.server)
            .await;
    }

    /// Mock REST endpoint for adding a sub-issue (POST).
    pub async fn add_sub_issue(&self, issue_number: u64) {
        Mock::given(method("POST"))
            .and(path(format!(
                "/repos/{}/{}/issues/{}/sub_issues",
                self.owner, self.repo, issue_number
            )))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "id": 1,
                "number": issue_number,
                "title": "Sub Issue"
            })))
            .mount(self.server)
            .await;
    }

    /// Mock REST endpoint for removing a sub-issue (DELETE).
    /// Note: endpoint uses singular "sub_issue" for DELETE.
    pub async fn remove_sub_issue(&self, issue_number: u64) {
        Mock::given(method("DELETE"))
            .and(path(format!(
                "/repos/{}/{}/issues/{}/sub_issue",
                self.owner, self.repo, issue_number
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 1,
                "number": issue_number,
                "title": "Sub Issue"
            })))
            .mount(self.server)
            .await;
    }

    /// Mock REST endpoint for getting an issue's ID (GET /repos/{owner}/{repo}/issues/{number}).
    pub async fn get_issue_id(&self, issue_number: u64, issue_id: u64) {
        Mock::given(method("GET"))
            .and(path(format!(
                "/repos/{}/{}/issues/{}",
                self.owner, self.repo, issue_number
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(mock_issue_with_id(
                self.owner,
                self.repo,
                issue_number,
                issue_id,
            )))
            .mount(self.server)
            .await;
    }

    /// Mock GraphQL endpoint for fetching issue templates.
    ///
    /// Uses `body_string_contains` to distinguish from other GraphQL queries.
    pub async fn graphql_issue_templates(
        &self,
        templates: &[crate::commands::gh::issue_agent::models::IssueTemplate],
    ) {
        let template_nodes: Vec<serde_json::Value> = templates
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "title": t.title,
                    "body": t.body,
                    "about": t.about,
                    "filename": t.filename,
                    "labels": {
                        "nodes": t.labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()
                    },
                    "assignees": {
                        "nodes": t.assignees.iter().map(|a| json!({"login": a})).collect::<Vec<_>>()
                    }
                })
            })
            .collect();

        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("issueTemplates"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "repository": {
                        "issueTemplates": template_nodes
                    }
                }
            })))
            .mount(self.server)
            .await;
    }

    /// Mock GraphQL endpoint for fetching comments.
    ///
    /// Uses `body_string_contains` to distinguish from timeline events query.
    pub async fn graphql_comments(&self, comments: &[RemoteComment<'_>]) {
        self.graphql_comments_with_options(comments, "2024-01-01T12:00:00Z", None)
            .await;
    }

    /// Mock GraphQL comments with a custom update timestamp and match limit.
    pub async fn graphql_comments_with_options(
        &self,
        comments: &[RemoteComment<'_>],
        updated_at: &str,
        max_matches: Option<u64>,
    ) {
        self.graphql_comments_with_created_at_options(
            comments,
            "2024-01-01T12:00:00Z",
            updated_at,
            max_matches,
        )
        .await;
    }

    pub async fn graphql_comments_with_created_at_options(
        &self,
        comments: &[RemoteComment<'_>],
        created_at: &str,
        updated_at: &str,
        max_matches: Option<u64>,
    ) {
        let page_count = comments.len().div_ceil(100).max(1);
        for page_index in 0..page_count {
            let request_cursor = if page_index == 0 {
                "\"cursor\":null".to_string()
            } else {
                format!("\"cursor\":\"comments-cursor-{page_index}\"")
            };
            let end_cursor = (page_index + 1 < page_count)
                .then(|| format!("comments-cursor-{}", page_index + 1));
            let page_start = page_index * 100;
            let page_end = (page_start + 100).min(comments.len());
            let nodes: Vec<serde_json::Value> = comments[page_start..page_end]
                .iter()
                .map(|comment| {
                    json!({
                        "id": comment.id,
                        "databaseId": comment.database_id,
                        "author": {"login": comment.author},
                        "createdAt": created_at,
                        "updatedAt": updated_at,
                        "body": comment.body
                    })
                })
                .collect();

            let mut mock = Mock::given(method("POST"))
                .and(path("/graphql"))
                .and(body_string_contains("comments(first: 100, after: $cursor)"))
                .and(body_string_contains(request_cursor))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "data": {
                        "repository": {
                            "issue": {
                                "comments": {
                                    "nodes": nodes,
                                    "pageInfo": {
                                        "hasNextPage": page_index + 1 < page_count,
                                        "endCursor": end_cursor
                                    }
                                }
                            }
                        }
                    }
                })));
            if let Some(max_matches) = max_matches {
                mock = mock.up_to_n_times(max_matches);
            }
            mock.mount(self.server).await;
        }
    }

    /// Mock GraphQL endpoint for fetching timeline events.
    ///
    /// Uses `body_string_contains` to distinguish from comments query.
    pub async fn graphql_timeline_events(&self, events: &[RemoteTimelineEvent<'_>]) {
        let nodes: Vec<serde_json::Value> = events.iter().map(|e| e.to_graphql_json()).collect();

        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("timelineItems(first:"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "repository": {
                        "issue": {
                            "timelineItems": {
                                "nodes": nodes,
                                "pageInfo": {
                                    "hasNextPage": false,
                                    "endCursor": null
                                }
                            }
                        }
                    }
                }
            })))
            .mount(self.server)
            .await;
    }

    /// Create a repository info mock builder.
    pub fn repo_info(&self) -> MockRepoInfoBuilder<'_> {
        MockRepoInfoBuilder {
            server: self.server,
            owner: self.owner,
            repo: self.repo,
            is_private: false,
            default_branch: "main",
        }
    }

    /// Create a pull request mock builder.
    pub fn pull_request(&self, number: u64) -> MockPullRequestBuilder<'_> {
        MockPullRequestBuilder {
            server: self.server,
            owner: self.owner,
            repo: self.repo,
            number,
        }
    }

    /// Create a pull request stack mock builder.
    pub fn stack(&self, number: u64) -> MockPullRequestStackBuilder<'_> {
        MockPullRequestStackBuilder {
            server: self.server,
            owner: self.owner,
            repo: self.repo,
            number,
        }
    }

    /// Mock GET /repos/{owner}/{repo}/pulls returning empty list (no existing PRs).
    pub async fn list_pull_requests_empty(&self) {
        Mock::given(method("GET"))
            .and(path(format!("/repos/{}/{}/pulls", self.owner, self.repo)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(self.server)
            .await;
    }

    /// Mock GET /repos/{owner}/{repo}/pulls for a specific branch with no PRs.
    pub async fn list_pull_requests_empty_for_branch(&self, branch: &str) {
        Mock::given(method("GET"))
            .and(path(format!("/repos/{}/{}/pulls", self.owner, self.repo)))
            .and(query_param("head", format!("{}:{branch}", self.owner)))
            .and(query_param("state", "all"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(self.server)
            .await;
    }

    /// Mock GET /repos/{owner}/{repo}/pulls for an open PR on a branch with no results.
    pub async fn list_open_pull_requests_empty_for_branch(&self, branch: &str) {
        Mock::given(method("GET"))
            .and(path(format!("/repos/{}/{}/pulls", self.owner, self.repo)))
            .and(query_param("head", format!("{}:{branch}", self.owner)))
            .and(query_param("state", "open"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(self.server)
            .await;
    }

    /// Mock GET /repos/{owner}/{repo}/pulls returning a PR for specific branch.
    pub async fn list_pull_requests_with(
        &self,
        pr_number: u64,
        title: &str,
        body: &str,
        head: &str,
    ) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([mock_pull_request(
                    owner, repo, pr_number, title, body, head
                )])),
            )
            .mount(self.server)
            .await;
    }

    /// Mock GET /repos/{owner}/{repo}/pulls returning a merged PR for a branch.
    pub async fn list_pull_requests_with_merged(&self, head: &str) {
        let owner = self.owner;
        let repo = self.repo;
        let mut pull_request = mock_pull_request(owner, repo, 16, "Merged change", "Body", head);
        pull_request["state"] = json!("closed");
        pull_request["merged_at"] = json!("2026-01-01T00:00:00Z");
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "all"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([pull_request])))
            .mount(self.server)
            .await;
    }

    /// Mock GET /repos/{owner}/{repo}/pulls returning an open PR for a branch.
    pub async fn list_open_pull_requests_with(
        &self,
        pr_number: u64,
        title: &str,
        body: &str,
        head: &str,
    ) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "open"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([mock_pull_request(
                    owner, repo, pr_number, title, body, head
                )])),
            )
            .mount(self.server)
            .await;
    }

    /// Mock open PRs for a branch with their base branches in response order.
    pub async fn list_open_pull_requests_with_bases(&self, head: &str, base_branches: &[&str]) {
        let owner = self.owner;
        let repo = self.repo;
        let pull_requests = base_branches
            .iter()
            .map(|base_branch| {
                mock_pull_request_with_base(
                    owner,
                    repo,
                    1,
                    "Example change",
                    "Body",
                    head,
                    base_branch,
                )
            })
            .collect::<Vec<_>>();
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "open"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!(pull_requests)))
            .mount(self.server)
            .await;
    }

    /// Mock open PRs with their head repositories and base branches in response order.
    pub async fn list_open_pull_requests_with_head_repositories_and_bases(
        &self,
        head: &str,
        pull_requests: &[(&str, &str)],
    ) {
        let owner = self.owner;
        let repo = self.repo;
        let pull_requests = pull_requests
            .iter()
            .enumerate()
            .map(|(index, (head_repository, base_branch))| {
                let mut pull_request = mock_pull_request_with_base(
                    owner,
                    repo,
                    index as u64 + 1,
                    "Example change",
                    "Body",
                    head,
                    base_branch,
                );
                pull_request["head"]["repo"]["full_name"] = json!(head_repository);
                pull_request
            })
            .collect::<Vec<_>>();
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "open"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!(pull_requests)))
            .mount(self.server)
            .await;
    }

    /// Mock a delayed open PR response for a branch.
    pub async fn list_open_pull_requests_with_delay(&self, head: &str, delay: std::time::Duration) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "open"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(delay)
                    .set_body_json(json!([])),
            )
            .mount(self.server)
            .await;
    }

    /// Mock an open PR API error for a branch.
    pub async fn list_open_pull_requests_error_for_branch(&self, head: &str, status: u16) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "open"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "message": "Example API failure"
            })))
            .mount(self.server)
            .await;
    }

    /// Mock an open PR whose head branch comes from the specified repository.
    pub async fn list_open_pull_requests_with_head_repo(
        &self,
        pr_number: u64,
        title: &str,
        body: &str,
        head: &str,
        head_repository: &str,
    ) {
        let owner = self.owner;
        let repo = self.repo;
        let mut pull_request = mock_pull_request(owner, repo, pr_number, title, body, head);
        pull_request["head"]["repo"]["full_name"] = json!(head_repository);
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .and(query_param("head", format!("{owner}:{head}")))
            .and(query_param("state", "open"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([pull_request])))
            .mount(self.server)
            .await;
    }

    /// Mock PATCH /repos/{owner}/{repo}/pulls/{pr_number} for updating PR.
    pub async fn update_pull_request(&self, pr_number: u64, title: &str, body: &str, head: &str) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("PATCH"))
            .and(path(format!("/repos/{owner}/{repo}/pulls/{pr_number}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(mock_pull_request(owner, repo, pr_number, title, body, head)),
            )
            .mount(self.server)
            .await;
    }
}

/// Builder for mocking issue endpoints.
pub struct MockIssueBuilder<'a> {
    server: &'a MockServer,
    owner: &'a str,
    repo: &'a str,
    number: u64,
    title: &'a str,
    body: &'a str,
    updated_at: &'a str,
    labels: Vec<&'a str>,
    assignees: Vec<&'a str>,
    last_edited_at: Option<&'a str>,
}

impl<'a> MockIssueBuilder<'a> {
    /// Set the issue title.
    pub fn title(mut self, title: &'a str) -> Self {
        self.title = title;
        self
    }

    /// Set the issue body.
    pub fn body(mut self, body: &'a str) -> Self {
        self.body = body;
        self
    }

    /// Set the updated_at timestamp.
    pub fn updated_at(mut self, updated_at: &'a str) -> Self {
        self.updated_at = updated_at;
        self
    }

    /// Set the labels.
    pub fn labels(mut self, labels: Vec<&'a str>) -> Self {
        self.labels = labels;
        self
    }

    /// Mirror the create request so reconciliation tests see GitHub's returned metadata.
    pub fn assignees(mut self, assignees: Vec<&'a str>) -> Self {
        self.assignees = assignees;
        self
    }

    /// Set the lastEditedAt timestamp.
    pub fn last_edited_at(mut self, ts: &'a str) -> Self {
        self.last_edited_at = Some(ts);
        self
    }

    /// Mount mock for GraphQL issue query (success).
    /// This replaces the REST API mock since get_issue now uses GraphQL.
    /// Uses `body_string_contains("lastEditedAt")` to distinguish from comments query.
    pub async fn get(self) {
        let labels_json: Vec<serde_json::Value> =
            self.labels.iter().map(|l| json!({"name": l})).collect();

        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains("lastEditedAt"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "repository": {
                        "issue": {
                            "number": self.number,
                            "title": self.title,
                            "body": self.body,
                            "state": "OPEN",
                            "labels": {"nodes": labels_json},
                            "assignees": {"nodes": []},
                            "milestone": null,
                            "author": {"login": "testuser"},
                            "createdAt": "2024-01-01T00:00:00Z",
                            "updatedAt": self.updated_at,
                            "lastEditedAt": self.last_edited_at
                        }
                    }
                }
            })))
            .mount(self.server)
            .await;
    }

    /// Mount mock for GET /repos/{owner}/{repo}/issues/{number} returning 404.
    pub async fn get_not_found(self) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/issues/{number}")))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "message": "Not Found",
                "documentation_url": "https://docs.github.com/rest"
            })))
            .mount(self.server)
            .await;
    }

    /// Mount mock for PATCH /repos/{owner}/{repo}/issues/{number}.
    pub async fn update(self) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("PATCH"))
            .and(path(format!("/repos/{owner}/{repo}/issues/{number}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(mock_issue(
                owner,
                repo,
                number,
                "Test Issue",
                "Updated body",
                "2024-01-03T00:00:00Z",
            )))
            .mount(self.server)
            .await;
    }

    /// Pin field-specific PATCH payloads so REST updates do not target unrelated fields.
    pub async fn update_with_body(self, expected_body: serde_json::Value) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("PATCH"))
            .and(path(format!("/repos/{owner}/{repo}/issues/{number}")))
            .and(body_json(expected_body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(self.server)
            .await;
    }

    /// Mount mock for POST /repos/{owner}/{repo}/issues/{number}/labels.
    pub async fn add_labels(self) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("POST"))
            .and(path(format!(
                "/repos/{owner}/{repo}/issues/{number}/labels"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([mock_label("enhancement")])),
            )
            .mount(self.server)
            .await;
    }

    /// Mount mock for DELETE /repos/{owner}/{repo}/issues/{number}/labels/{label}.
    pub async fn remove_label(self, label: &str) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("DELETE"))
            .and(path(format!(
                "/repos/{owner}/{repo}/issues/{number}/labels/{label}"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(self.server)
            .await;
    }

    /// Mount mock for POST /repos/{owner}/{repo}/issues (create new issue).
    pub async fn create(self) {
        self.mount_create(None).await;
    }

    /// Mock a failed create response after the request may have reached GitHub.
    pub async fn create_error(self, status: u16) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("POST"))
            .and(path(format!("/repos/{owner}/{repo}/issues")))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "message": "response was lost"
            })))
            .mount(self.server)
            .await;
    }

    /// Require an exact request body so create-payload regressions fail the caller's test.
    pub async fn create_matching_body(self, expected_body: serde_json::Value) {
        self.mount_create(Some(expected_body)).await;
    }

    async fn mount_create(self, expected_body: Option<serde_json::Value>) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        let assignees = self.assignees;
        let mut mock =
            Mock::given(method("POST")).and(path(format!("/repos/{owner}/{repo}/issues")));
        if let Some(expected_body) = expected_body {
            mock = mock.and(body_json(expected_body));
        }
        let mut issue = mock_issue_with_labels(
            owner,
            repo,
            number,
            self.title,
            self.body,
            self.updated_at,
            &self.labels,
        );
        issue["assignees"] = json!(
            assignees
                .iter()
                .map(|login| mock_user(login))
                .collect::<Vec<_>>()
        );
        mock.respond_with(ResponseTemplate::new(201).set_body_json(issue))
            .mount(self.server)
            .await;
    }

    /// Mount mock for POST /repos/{owner}/{repo}/issues/{number}/comments.
    pub async fn create_comment(self) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("POST"))
            .and(path(format!(
                "/repos/{owner}/{repo}/issues/{number}/comments"
            )))
            .respond_with(ResponseTemplate::new(201).set_body_json(mock_comment(
                owner,
                repo,
                number,
                99999,
                "IC_new_comment",
                "testuser",
                "New comment",
            )))
            .mount(self.server)
            .await;
    }

    /// Mock a comment creation response that fails after the request may have reached GitHub.
    pub async fn create_comment_error(self, status: u16) {
        let owner = self.owner;
        let repo = self.repo;
        let number = self.number;
        Mock::given(method("POST"))
            .and(path(format!(
                "/repos/{owner}/{repo}/issues/{number}/comments"
            )))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "message": "comment response was lost"
            })))
            .mount(self.server)
            .await;
    }
}

/// Builder for mocking comment update/delete endpoints.
pub struct MockCommentBuilder<'a> {
    server: &'a MockServer,
    owner: &'a str,
    repo: &'a str,
}

impl<'a> MockCommentBuilder<'a> {
    /// Mount mock for PATCH /repos/{owner}/{repo}/issues/comments/{id}.
    pub async fn update(self) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("PATCH"))
            .and(path_regex(format!(
                r"/repos/{owner}/{repo}/issues/comments/\d+"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(mock_comment(
                owner,
                repo,
                1,
                12345,
                "IC_updated",
                "testuser",
                "Updated comment",
            )))
            .mount(self.server)
            .await;
    }

    /// Mount mock for DELETE /repos/{owner}/{repo}/issues/comments/{id}.
    pub async fn delete(self) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("DELETE"))
            .and(path_regex(format!(
                r"/repos/{owner}/{repo}/issues/comments/\d+"
            )))
            .respond_with(ResponseTemplate::new(204))
            .mount(self.server)
            .await;
    }
}

/// Builder for mocking repository info endpoints.
pub struct MockRepoInfoBuilder<'a> {
    server: &'a MockServer,
    owner: &'a str,
    repo: &'a str,
    is_private: bool,
    default_branch: &'a str,
}

impl<'a> MockRepoInfoBuilder<'a> {
    /// Set whether the repository is private.
    pub fn private(mut self, is_private: bool) -> Self {
        self.is_private = is_private;
        self
    }

    /// Set the default branch.
    pub fn default_branch(mut self, branch: &'a str) -> Self {
        self.default_branch = branch;
        self
    }

    /// Mount mock for GET /repos/{owner}/{repo}.
    pub async fn get(self) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(mock_repository(
                owner,
                repo,
                self.is_private,
                self.default_branch,
            )))
            .mount(self.server)
            .await;
    }
}

/// Builder for mocking pull request endpoints.
pub struct MockPullRequestBuilder<'a> {
    server: &'a MockServer,
    owner: &'a str,
    repo: &'a str,
    number: u64,
}

/// Builder for mocking pull request stack endpoints.
pub struct MockPullRequestStackBuilder<'a> {
    server: &'a MockServer,
    owner: &'a str,
    repo: &'a str,
    number: u64,
}

impl MockPullRequestStackBuilder<'_> {
    /// Mock GET /repos/{owner}/{repo}/pulls/{number} with no stack membership.
    pub async fn get_empty_for_pull_request(self, pull_request: u64) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls/{pull_request}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "stack": null })))
            .mount(self.server)
            .await;
    }

    /// Mock GET /repos/{owner}/{repo}/pulls/{number} with stack membership.
    pub async fn get_for_pull_request(self, pull_request: u64, position: u64, size: u64) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls/{pull_request}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "stack": {
                    "number": self.number,
                    "position": position,
                    "size": size,
                }
            })))
            .mount(self.server)
            .await;
    }

    /// Mock POST /repos/{owner}/{repo}/stacks with a successful response.
    pub async fn create(self, pull_requests: &[u64]) {
        self.create_with_status(pull_requests, 201).await;
    }

    /// Mock POST /repos/{owner}/{repo}/stacks with a configured status.
    pub async fn create_with_status(self, pull_requests: &[u64], status: u16) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("POST"))
            .and(path(format!("/repos/{owner}/{repo}/stacks")))
            .and(body_json(json!({ "pull_requests": pull_requests })))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(if status < 300 {
                    mock_stack(self.number, pull_requests)
                } else {
                    json!({ "message": "stack creation rejected" })
                }),
            )
            .mount(self.server)
            .await;
    }

    /// Mock POST /repos/{owner}/{repo}/stacks/{number}/add with a successful response.
    pub async fn add(self, pull_requests: &[u64]) {
        self.add_with_status(pull_requests, 201).await;
    }

    /// Mock POST /repos/{owner}/{repo}/stacks/{number}/add with a configured status.
    pub async fn add_with_status(self, pull_requests: &[u64], status: u16) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("POST"))
            .and(path(format!(
                "/repos/{owner}/{repo}/stacks/{}/add",
                self.number
            )))
            .and(body_json(json!({ "pull_requests": pull_requests })))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(if status < 300 {
                    mock_stack(self.number, pull_requests)
                } else {
                    json!({ "message": "stack extension rejected" })
                }),
            )
            .mount(self.server)
            .await;
    }
}

fn mock_stack(number: u64, pull_requests: &[u64]) -> serde_json::Value {
    json!({
        "number": number,
        "pull_requests": pull_requests
            .iter()
            .map(|number| json!({ "number": number }))
            .collect::<Vec<_>>(),
    })
}

impl<'a> MockPullRequestBuilder<'a> {
    /// Mount a successful reply endpoint response.
    pub async fn reply_comment(self) {
        self.reply_comment_status_sequence(vec![201]).await;
    }

    /// Mount a reply endpoint response with the requested status.
    pub async fn reply_comment_error(self, status: u16) {
        self.reply_comment_status_sequence(vec![status]).await;
    }

    /// Mount reply endpoint responses in request order, repeating the last status if needed.
    pub async fn reply_comment_status_sequence(self, statuses: Vec<u16>) {
        let owner = self.owner;
        let repo = self.repo;
        let statuses = Arc::new(statuses);
        let calls = Arc::new(AtomicUsize::new(0));
        Mock::given(method("POST"))
            .and(path(format!(
                "/repos/{owner}/{repo}/pulls/{}/comments",
                self.number
            )))
            .respond_with(move |_request: &wiremock::Request| {
                let index = calls.fetch_add(1, Ordering::SeqCst);
                let status = statuses
                    .get(index)
                    .or_else(|| statuses.last())
                    .copied()
                    .unwrap_or(500);
                let body = if status < 300 {
                    json!({})
                } else {
                    json!({ "message": "reply response was lost" })
                };
                ResponseTemplate::new(status).set_body_json(body)
            })
            .mount(self.server)
            .await;
    }

    /// Mount mock for POST /repos/{owner}/{repo}/pulls.
    pub async fn create(self) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("POST"))
            .and(path(format!("/repos/{owner}/{repo}/pulls")))
            .respond_with(ResponseTemplate::new(201).set_body_json(mock_pull_request(
                owner,
                repo,
                self.number,
                "Test PR",
                "Test body",
                "feature",
            )))
            .mount(self.server)
            .await;
    }

    /// Mount mock for GET /repos/{owner}/{repo}/pulls/{number}.
    pub async fn get_body(self, body: Option<&str>) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls/{}", self.number)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "number": self.number,
                "title": "A sample pull request",
                "state": "open",
                "html_url": format!("https://github.com/{owner}/{repo}/pull/{}", self.number),
                "body": body,
                "merged_at": null,
            })))
            .mount(self.server)
            .await;
    }

    /// Mount a failing GET /repos/{owner}/{repo}/pulls/{number} response.
    pub async fn get_body_error(self, status: u16) {
        let owner = self.owner;
        let repo = self.repo;
        Mock::given(method("GET"))
            .and(path(format!("/repos/{owner}/{repo}/pulls/{}", self.number)))
            .respond_with(ResponseTemplate::new(status))
            .mount(self.server)
            .await;
    }

    /// Require a body-only request when updating a pull request.
    pub async fn update_body_matching(self, body: &str) {
        let owner = self.owner;
        let repo = self.repo;
        let expected_body = json!({ "body": body });
        Mock::given(method("PATCH"))
            .and(path(format!("/repos/{owner}/{repo}/pulls/{}", self.number)))
            .and(body_json(expected_body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "number": self.number,
                "title": "A sample pull request",
                "state": "open",
                "html_url": format!("https://github.com/{owner}/{repo}/pull/{}", self.number),
                "body": body,
                "merged_at": null,
            })))
            .mount(self.server)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::github::RepoClient;

    #[tokio::test]
    async fn mock_server_returns_repository_info() {
        let mock = GitHubMockServer::start().await;
        mock.repo("owner", "repo").repo_info().get().await;

        let client = mock.client();
        let is_private = client.is_repo_private("owner", "repo").await.unwrap();
        assert!(!is_private);
    }

    #[tokio::test]
    async fn mock_server_returns_configured_default_branch() {
        let mock = GitHubMockServer::start().await;
        mock.repo("owner", "repo")
            .repo_info()
            .default_branch("develop")
            .get()
            .await;

        let client = mock.client();
        let branch = client.get_default_branch("owner", "repo").await.unwrap();
        assert_eq!(branch, "develop");
    }
}
