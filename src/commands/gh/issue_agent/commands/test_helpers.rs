//! Test helpers shared across issue-agent command tests.

use crate::commands::gh::issue_agent::models::IssueMetadata;
use crate::commands::gh::issue_agent::storage::IssueStorage;
// Re-export for tests that import from test_helpers
pub use crate::infra::github::{GitHubMockServer, RemoteComment, RemoteTimelineEvent};
use indoc::formatdoc;
use rstest::fixture;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// Create a temporary directory for test storage.
#[fixture]
pub fn test_dir() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// Create metadata JSON with all fields including last edited timestamp.
pub fn create_metadata_json_full(
    number: i64,
    title: &str,
    updated_at: &str,
    labels: &[&str],
    last_edited_at: Option<&str>,
) -> String {
    let metadata = IssueMetadata {
        number,
        title: title.to_string(),
        state: "OPEN".to_string(),
        labels: labels.iter().map(|s| s.to_string()).collect(),
        assignees: vec![],
        milestone: None,
        author: "testuser".to_string(),
        created_at: "2024-01-01T00:00:00+00:00".to_string(),
        updated_at: updated_at.to_string(),
        last_edited_at: last_edited_at.map(|s| s.to_string()),
        parent_issue: None,
        sub_issues: vec![],
    };
    serde_json::to_string(&metadata).unwrap()
}

/// Create a comment file content with metadata headers.
pub fn create_comment_file(
    author: &str,
    created_at: &str,
    id: &str,
    database_id: u64,
    body: &str,
) -> String {
    format_comment_file(author, created_at, None, id, database_id, body)
}

/// Create a comment file with an update timestamp in its metadata.
pub fn create_comment_file_with_updated_at(
    author: &str,
    created_at: &str,
    updated_at: &str,
    id: &str,
    database_id: u64,
    body: &str,
) -> String {
    format_comment_file(author, created_at, Some(updated_at), id, database_id, body)
}

fn format_comment_file(
    author: &str,
    created_at: &str,
    updated_at: Option<&str>,
    id: &str,
    database_id: u64,
    body: &str,
) -> String {
    let updated_at_line = updated_at.map_or_else(String::new, |timestamp| {
        format!("<!-- updatedAt: {timestamp} -->\n")
    });
    formatdoc! {"
        <!-- author: {author} -->
        <!-- createdAt: {created_at} -->
        {updated_at_line}<!-- id: {id} -->
        <!-- databaseId: {database_id} -->

        {body}"}
}

/// Write a local comment file to the storage directory.
pub fn setup_local_comment(dir: &Path, filename: &str, content: &str) {
    let comments_dir = dir.join("comments");
    fs::create_dir_all(&comments_dir).unwrap();
    fs::write(comments_dir.join(filename), content).unwrap();
}

// Default timestamps for tests
pub const DEFAULT_TS: &str = "2024-01-02T00:00:00+00:00";

/// Macro to generate builder setter methods.
macro_rules! builder_setters {
    ($($field:ident: $ty:ty),* $(,)?) => {
        $(
            pub fn $field(mut self, v: $ty) -> Self {
                self.$field = v;
                self
            }
        )*
    };
}

/// Test fixture builder with sensible defaults.
///
/// Use this to set up GitHubMockServer and local storage for integration tests.
/// Only specify the fields you want to change from defaults.
///
/// # Example
/// ```ignore
/// let (mock, storage) = TestSetup::new(test_dir.path())
///     .remote_title("Old Title")
///     .local_title("New Title")
///     .build()
///     .await;
/// let client = mock.client();
/// ```
pub struct TestSetup<'a> {
    dir: &'a Path,
    // Remote state (what GitHub API returns)
    pub remote_title: &'a str,
    pub remote_body: &'a str,
    pub remote_ts: &'a str,
    pub remote_last_edited_at: Option<&'a str>,
    pub remote_labels: Vec<&'a str>,
    pub remote_comments: Vec<RemoteComment<'a>>,
    pub remote_comments_updated_at: &'a str,
    pub comments_after_initial_fetch: Option<(Vec<RemoteComment<'a>>, &'a str)>,
    pub comments_after_initial_fetch_created_at: Option<&'a str>,
    // Local state (what's in the storage directory)
    pub local_title: &'a str,
    pub local_body: &'a str,
    pub local_labels: Vec<&'a str>,
    pub local_ts: &'a str,
    pub local_last_edited_at: Option<&'a str>,
    // Mock client config
    pub current_user: &'a str,
}

impl<'a> TestSetup<'a> {
    pub fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            remote_title: "Title",
            remote_body: "Body",
            remote_ts: DEFAULT_TS,
            remote_last_edited_at: None,
            remote_labels: vec!["bug"],
            remote_comments: vec![],
            remote_comments_updated_at: "2024-01-01T12:00:00Z",
            comments_after_initial_fetch: None,
            comments_after_initial_fetch_created_at: None,
            local_title: "Title",
            local_body: "Body",
            local_labels: vec!["bug"],
            local_ts: DEFAULT_TS,
            local_last_edited_at: None,
            current_user: "testuser",
        }
    }

    builder_setters! {
        remote_title: &'a str,
        remote_body: &'a str,
        remote_ts: &'a str,
        remote_last_edited_at: Option<&'a str>,
        remote_labels: Vec<&'a str>,
        remote_comments: Vec<RemoteComment<'a>>,
        remote_comments_updated_at: &'a str,
        comments_after_initial_fetch: Option<(Vec<RemoteComment<'a>>, &'a str)>,
        comments_after_initial_fetch_created_at: Option<&'a str>,
        local_title: &'a str,
        local_body: &'a str,
        local_labels: Vec<&'a str>,
        local_ts: &'a str,
        local_last_edited_at: Option<&'a str>,
    }

    /// Build the GitHubMockServer and IssueStorage.
    pub async fn build(self) -> (GitHubMockServer, IssueStorage) {
        let mock = GitHubMockServer::start().await;
        let ctx = mock.repo("owner", "repo");

        // Set up remote issue mock
        let mut issue_builder = ctx
            .issue(123)
            .title(self.remote_title)
            .body(self.remote_body)
            .updated_at(self.remote_ts)
            .labels(self.remote_labels);

        if let Some(ts) = self.remote_last_edited_at {
            issue_builder = issue_builder.last_edited_at(ts);
        }
        issue_builder.get().await;

        // Set up remote comments mock
        if let Some((comments, updated_at)) = self.comments_after_initial_fetch {
            ctx.graphql_comments_with_options(
                &self.remote_comments,
                self.remote_comments_updated_at,
                Some(1),
            )
            .await;
            if let Some(created_at) = self.comments_after_initial_fetch_created_at {
                ctx.graphql_comments_with_created_at_options(
                    &comments, created_at, updated_at, None,
                )
                .await;
            } else {
                ctx.graphql_comments_with_options(&comments, updated_at, None)
                    .await;
            }
        } else {
            ctx.graphql_comments_with_options(
                &self.remote_comments,
                self.remote_comments_updated_at,
                None,
            )
            .await;
        }

        // Set up remote sub-issues mock (empty by default)
        ctx.sub_issues_empty(123).await;

        // Set up current user mock
        mock.current_user(self.current_user).await;

        // Set up local storage
        fs::create_dir_all(self.dir).unwrap();
        fs::write(self.dir.join("issue.md"), format!("{}\n", self.local_body)).unwrap();
        fs::write(
            self.dir.join("metadata.json"),
            create_metadata_json_full(
                123,
                self.local_title,
                self.local_ts,
                &self.local_labels,
                self.local_last_edited_at,
            ),
        )
        .unwrap();

        let storage = IssueStorage::from_dir(self.dir);

        // Approve issue.md so push tests pass the approval check.
        // metadata.json does not exist in production (metadata is in issue.md frontmatter),
        // but tests use legacy format with separate files. The approval check only looks
        // at issue.md since that's where all issue data lives.
        approve_file(&self.dir.join("issue.md"));

        (mock, storage)
    }
}

/// Record an approval for the given path, simulating `a gh issue-agent review` approval.
pub fn approve_file(path: &Path) {
    use crate::shared::human_in_the_loop::ApprovalManager;
    use crate::shared::testing::init_approval_dir;

    init_approval_dir();
    if path.exists() {
        let manager = ApprovalManager::new(path);
        manager.save().unwrap();
    }
}
