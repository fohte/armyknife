//! Integration tests for push command using wiremock.

use super::*;
use crate::commands::gh::issue_agent::commands::test_helpers::{
    TestSetup, approve_file, create_comment_file, create_comment_file_with_updated_at,
    setup_local_comment, test_dir,
};
use crate::commands::gh::issue_agent::models::IssueFrontmatter;
use crate::commands::gh::issue_agent::storage::{CommentSnapshot, IssueContent, IssueStorage};
use crate::commands::gh::issue_agent::testing::factories;
use crate::infra::github::{GitHubMockServer, RemoteComment, post_attempt::PostAttempt};
use crate::shared::human_in_the_loop::{
    ReviewDocumentAction, ReviewDocumentActionResult, document_hash, save_action_result,
};
use indoc::formatdoc;
use rstest::{fixture, rstest};
use tempfile::TempDir;

fn make_args(dry_run: bool, force: bool, edit_others: bool) -> PushArgs {
    make_args_full(dry_run, force, edit_others, false)
}

fn make_args_full(dry_run: bool, force: bool, edit_others: bool, allow_delete: bool) -> PushArgs {
    PushArgs {
        target: "123".to_string(),
        repo: Some("owner/repo".to_string()),
        dry_run,
        force,
        edit_others,
        allow_delete,
    }
}

fn make_remote_comment<'a>(
    author: &'a str,
    id: &'a str,
    database_id: i64,
    body: &'a str,
) -> RemoteComment<'a> {
    RemoteComment {
        id,
        database_id,
        author,
        body,
    }
}

async fn comment_write_requests(
    mock: &GitHubMockServer,
) -> Vec<(String, Option<serde_json::Value>)> {
    mock.received_requests()
        .await
        .into_iter()
        .filter(|request| {
            let path = request.url.path();
            path.ends_with("/comments") || path.contains("/issues/comments/")
        })
        .map(|request| {
            (
                request.method.to_string(),
                serde_json::from_slice(&request.body).ok(),
            )
        })
        .collect()
}

async fn mutation_requests(mock: &GitHubMockServer) -> Vec<(String, String)> {
    mock.received_requests()
        .await
        .into_iter()
        .filter_map(|request| {
            let path = request.url.path();
            let is_mutation = if path == "/graphql" {
                serde_json::from_slice::<serde_json::Value>(&request.body)
                    .ok()
                    .and_then(|body| body.get("query")?.as_str().map(str::to_owned))
                    .is_some_and(|query| query.trim_start().starts_with("mutation"))
            } else {
                request.method.as_str() != "GET"
            };
            is_mutation.then(|| (request.method.to_string(), path.to_owned()))
        })
        .collect()
}

fn issue_frontmatter(title: &str, labels: &[&str]) -> IssueFrontmatter {
    let issue = factories::issue_with(|issue| {
        issue.number = 123;
        issue.title = title.to_string();
        issue.labels = factories::labels(labels);
    });
    IssueFrontmatter::from_issue(&issue)
}

fn write_local_issue(storage: &IssueStorage, frontmatter: &IssueFrontmatter, body: &str) {
    let yaml = serde_yaml::to_string(frontmatter).unwrap();
    let content = formatdoc! {"
        ---
        {}---

        {}
    ", yaml, body};
    std::fs::write(storage.dir().join("issue.md"), content).unwrap();
}

fn remove_issue_approval(storage: &IssueStorage) {
    crate::shared::testing::init_approval_dir();
    let _ = crate::shared::human_in_the_loop::ApprovalManager::new(&storage.dir().join("issue.md"))
        .remove();
}

// Body update tests
#[rstest]
#[tokio::test]
async fn test_body_update_dry_run_no_api_call(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_body("Local")
        .remote_body("Remote")
        .build()
        .await;
    // Note: No mock_update_issue - it shouldn't be called in dry run

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(true, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_body_update(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_body("Local")
        .remote_body("Remote")
        .build()
        .await;
    let ctx = mock.repo("owner", "repo");
    ctx.issue(123).update().await;
    ctx.issue(123).get().await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_no_changes(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    // No API calls should be made when there are no changes

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[case::issue_comment(ReviewDocumentAction::PostComment, "comments/new_example.md")]
#[case::issue_body(ReviewDocumentAction::UpdateIssue, "issue.md")]
#[tokio::test]
async fn completed_watch_web_issue_actions_are_not_pushed_again(
    test_dir: TempDir,
    #[case] action: ReviewDocumentAction,
    #[case] relative_path: &str,
) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    let document_path = storage.dir().join(relative_path);
    let document_hash = if document_path.exists() {
        document_hash(&document_path).expect("review document hash should be computed")
    } else {
        "missing-document-hash".to_owned()
    };
    let action_result = ReviewDocumentActionResult::new(
        action,
        true,
        "Operation result.".to_owned(),
        document_hash,
        None,
    );
    save_action_result(&document_path, &action_result)
        .expect("watch-web action result should be saved");
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage,
        current_user: "testuser".to_owned(),
    };

    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        None,
    )
    .await
    .map(drop)
    .map_err(|error| error.to_string());
    let writes = mutation_requests(&mock).await;

    assert_eq!((result, writes), (Ok(()), Vec::new()));
}

#[rstest]
#[tokio::test]
async fn completed_watch_web_issue_action_advances_converged_issue_snapshot(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_title("Converged title")
        .local_title("Converged title")
        .build()
        .await;
    let issue_path = storage.dir().join("issue.md");
    write_local_issue(
        &storage,
        &issue_frontmatter("Converged title", &["bug"]),
        "Body",
    );
    storage
        .save_base_issue(&issue_frontmatter("Original title", &["bug"]), "Body")
        .unwrap();
    save_action_result(
        &issue_path,
        &ReviewDocumentActionResult::new(
            ReviewDocumentAction::UpdateIssue,
            true,
            "Issue body updated.".to_owned(),
            document_hash(&issue_path).expect("review document hash should be computed"),
            None,
        ),
    )
    .expect("watch-web action result should be saved");

    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage: storage.clone(),
        current_user: "testuser".to_owned(),
    };
    let client = mock.client();
    let first_result = run_with_context(&make_args(false, false, false), &context, &client, None)
        .await
        .map(drop)
        .map_err(|error| error.to_string());
    let base_title_after_convergence = storage
        .read_base_issue()
        .unwrap()
        .expect("issue baseline should exist")
        .frontmatter
        .fields
        .title;

    write_local_issue(
        &storage,
        &issue_frontmatter("Follow-up title", &["bug"]),
        "Body",
    );
    approve_file(&issue_path);
    let repo = mock.repo("owner", "repo");
    repo.issue(123).update().await;
    repo.issue(123).get().await;
    let second_result = run_with_context(&make_args(false, false, false), &context, &client, None)
        .await
        .map(drop)
        .map_err(|error| error.to_string());
    let writes = mutation_requests(&mock).await;

    assert_eq!(
        (
            first_result,
            base_title_after_convergence,
            second_result,
            writes,
        ),
        (
            Ok(()),
            "Converged title".to_owned(),
            Ok(()),
            vec![(
                "PATCH".to_owned(),
                "/repos/owner/repo/issues/123".to_owned(),
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_no_changes_dry_run(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    // No API calls should be made in dry run with no changes

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(true, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_updates_title(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_title("Old Title")
        .local_title("New Title")
        .build()
        .await;
    let ctx = mock.repo("owner", "repo");
    ctx.issue(123).update().await;
    ctx.issue(123).get().await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_updates_labels(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_labels(vec!["enhancement"])
        .build()
        .await;
    let ctx = mock.repo("owner", "repo");
    ctx.issue(123).remove_label("bug").await;
    ctx.issue(123).add_labels().await;
    ctx.issue(123).get().await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_no_op_push_preserves_remote_only_edit_and_snapshot(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_labels(vec!["remote-label"])
        .build()
        .await;
    storage
        .save_issue(&issue_frontmatter("Title", &["bug"]), "Body")
        .unwrap();
    remove_issue_approval(&storage);
    let expected_issue = storage.read_issue().unwrap();
    let expected_base = storage.read_base_issue().unwrap();

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());

    assert_eq!(
        (
            result,
            storage.read_issue().unwrap(),
            storage.read_base_issue().unwrap(),
        ),
        (Ok(()), expected_issue, expected_base),
    );
}

#[rstest]
#[tokio::test]
async fn test_remote_label_change_is_preserved_when_pushing_comment(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_labels(vec!["remote-label"])
        .build()
        .await;
    storage
        .save_issue(&issue_frontmatter("Title", &["bug"]), "Body")
        .unwrap();
    setup_local_comment(test_dir.path(), "new_agent_comment.md", "Added comment");
    let comment_path = test_dir.path().join("comments/new_agent_comment.md");
    approve_file(&comment_path);
    mock.repo("owner", "repo").issue(123).create_comment().await;

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());

    assert_eq!(
        (result, storage.read_metadata().unwrap().labels),
        (Ok(()), vec!["remote-label".to_string()]),
    );
}

#[rstest]
#[tokio::test]
async fn test_divergent_local_and_remote_labels_conflict(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_labels(vec!["remote-label"])
        .build()
        .await;
    storage
        .save_issue(&issue_frontmatter("Title", &["bug"]), "Body")
        .unwrap();
    write_local_issue(
        &storage,
        &issue_frontmatter("Title", &["local-label"]),
        "Body",
    );

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());

    assert_eq!(
        result,
        Err(
            "Remote has changed. Use --force to overwrite, or 'pull --force' to update local copy."
                .to_string()
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_local_label_change_requires_issue_approval(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    storage
        .save_issue(&issue_frontmatter("Title", &["bug"]), "Body")
        .unwrap();
    write_local_issue(
        &storage,
        &issue_frontmatter("Title", &["local-label"]),
        "Body",
    );
    remove_issue_approval(&storage);

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());
    let expected_error = format!(
        "The following files have not been approved. Run 'a gh issue-agent review <file>' for each:\n  {}",
        storage.dir().join("issue.md").display()
    );

    assert_eq!(result, Err(expected_error));
}

#[rstest]
#[tokio::test]
async fn test_missing_base_snapshot_keeps_legacy_label_approval(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_labels(vec!["remote-label"])
        .build()
        .await;
    remove_issue_approval(&storage);

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());
    let expected_error = format!(
        "The following files have not been approved. Run 'a gh issue-agent review <file>' for each:\n  {}",
        storage.dir().join("issue.md").display()
    );

    assert_eq!(result, Err(expected_error));
}

#[rstest]
#[tokio::test]
async fn test_converged_issue_fields_refresh_snapshot_without_rewriting_issue(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_title("Current title")
        .build()
        .await;
    storage
        .save_issue(&issue_frontmatter("Previous title", &["bug"]), "Body")
        .unwrap();
    let current_frontmatter = issue_frontmatter("Current title", &["bug"]);
    write_local_issue(&storage, &current_frontmatter, "Body");
    let expected_issue = IssueContent {
        frontmatter: current_frontmatter,
        body: "Body".to_string(),
    };
    let mut expected_base_frontmatter = issue_frontmatter("Current title", &["bug"]);
    expected_base_frontmatter.readonly.created_at = "2024-01-01T00:00:00+00:00".to_string();
    expected_base_frontmatter.readonly.updated_at = "2024-01-02T00:00:00+00:00".to_string();
    let expected_base = IssueContent {
        frontmatter: expected_base_frontmatter,
        body: "Body".to_string(),
    };

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());

    assert_eq!(
        (
            result,
            storage.read_issue().unwrap(),
            storage.read_base_issue().unwrap(),
        ),
        (Ok(()), expected_issue, Some(expected_base)),
    );
}

// Remote changed detection
#[rstest]
#[tokio::test]
async fn test_remote_changed_fails(test_dir: TempDir) {
    // Scenario: Local body was modified, and remote body was also edited.
    // This should fail due to conflict.
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_body("Modified body")
        .local_last_edited_at(Some("2024-01-01T00:00:00+00:00"))
        .remote_body("Original body")
        .remote_last_edited_at(Some("2024-01-02T00:00:00+00:00"))
        .build()
        .await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "Remote has changed. Use --force to overwrite, or 'pull --force' to update local copy."
    );
}

#[rstest]
#[tokio::test]
async fn test_remote_changed_force_overrides(test_dir: TempDir) {
    // Scenario: Same conflict as above, but with --force flag.
    // This should succeed because force bypasses conflict detection.
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_body("Modified body")
        .local_last_edited_at(Some("2024-01-01T00:00:00+00:00"))
        .remote_body("Original body")
        .remote_last_edited_at(Some("2024-01-02T00:00:00+00:00"))
        .build()
        .await;

    // Add mock for update since there will be a body change
    mock.repo("owner", "repo").issue(123).update().await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, true, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_invalid_repo_format(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    let args = PushArgs {
        target: "123".to_string(),
        repo: Some("invalid-format".to_string()),
        dry_run: false,
        force: false,
        edit_others: false,
        allow_delete: false,
    };

    let client = mock.client();
    let result = run_with_client_and_storage(&args, &client, &storage, "testuser").await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "Invalid input: Invalid repository format: invalid-format. Expected owner/repo"
    );
}

// Comment operations
#[rstest]
#[tokio::test]
async fn test_refreshes_own_comment_after_push(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser", "IC_abc", 12345, "Original",
        )])
        .comments_after_initial_fetch(Some((
            vec![make_remote_comment("testuser", "IC_abc", 12345, "Updated")],
            "2024-01-02T12:00:00Z",
        )))
        .build()
        .await;
    storage
        .save_base_comments(&[CommentSnapshot {
            id: "IC_abc".to_string(),
            body: "Original".to_string(),
        }])
        .unwrap();
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &create_comment_file_with_updated_at(
            "testuser",
            "2024-01-01T12:00:00+00:00",
            "2024-01-01T12:00:00+00:00",
            "IC_abc",
            12345,
            "Updated",
        ),
    );
    approve_file(&test_dir.path().join("comments/001_comment_12345.md"));
    let ctx = mock.repo("owner", "repo");
    ctx.comment().update().await;
    ctx.issue(123).get().await;

    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &mock.client(),
        &storage,
        "testuser",
    )
    .await;
    let comment_path = test_dir.path().join("comments/001_comment_12345.md");
    let comment_after_push = std::fs::read_to_string(&comment_path).unwrap();

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            comment_after_push,
            storage.read_base_comments().unwrap(),
        ),
        (
            Ok(()),
            formatdoc! {"
                <!-- author: testuser -->
                <!-- createdAt: 2024-01-01T12:00:00+00:00 -->
                <!-- updatedAt: 2024-01-02T12:00:00+00:00 -->
                <!-- id: IC_abc -->
                <!-- databaseId: 12345 -->

                Updated
            "
            },
            Some(vec![CommentSnapshot {
                id: "IC_abc".to_string(),
                body: "Updated".to_string(),
            }]),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_updates_own_comment_again_without_pull_after_refresh(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser", "IC_abc", 12345, "Original",
        )])
        .remote_comments_updated_at("2024-01-01T12:00:00Z")
        .comments_after_initial_fetch(Some((
            vec![make_remote_comment("testuser", "IC_abc", 12345, "Updated")],
            "2024-01-02T12:00:00Z",
        )))
        .build()
        .await;
    storage
        .save_base_comments(&[CommentSnapshot {
            id: "IC_abc".to_string(),
            body: "Original".to_string(),
        }])
        .unwrap();
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &create_comment_file_with_updated_at(
            "testuser",
            "2024-01-01T12:00:00+00:00",
            "2024-01-01T12:00:00+00:00",
            "IC_abc",
            12345,
            "Updated",
        ),
    );
    let comment_path = test_dir.path().join("comments/001_comment_12345.md");
    approve_file(&comment_path);
    let ctx = mock.repo("owner", "repo");
    ctx.comment().update().await;
    ctx.issue(123).get().await;

    let client = mock.client();
    let first_result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());
    let comment_after_first_push = std::fs::read_to_string(&comment_path).unwrap();
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &comment_after_first_push.replacen("Updated", "Updated again", 1),
    );
    approve_file(&comment_path);
    approve_file(&test_dir.path().join("issue.md"));

    let second_result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());
    let comment_requests = comment_write_requests(&mock).await;

    assert_eq!(
        (first_result, second_result, comment_requests),
        (
            Ok(()),
            Ok(()),
            vec![
                (
                    "PATCH".to_string(),
                    Some(serde_json::json!({"body": "Updated"}))
                ),
                (
                    "PATCH".to_string(),
                    Some(serde_json::json!({"body": "Updated again"})),
                ),
            ],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_remote_comment_posted_after_pull_is_not_deleted(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "otheruser",
            "IC_new",
            12346,
            "New",
        )])
        .build()
        .await;
    storage.save_base_comments(&[]).unwrap();

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args_full(false, false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;

    assert_eq!(
        result
            .map(|_| storage.read_base_comments().unwrap())
            .unwrap(),
        Some(vec![]),
    );
}

#[rstest]
#[tokio::test]
async fn test_remote_only_edit_does_not_require_edit_others(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "otheruser",
            "IC_abc",
            12345,
            "Remote edit",
        )])
        .build()
        .await;
    storage
        .save_base_comments(&[CommentSnapshot {
            id: "IC_abc".to_string(),
            body: "Original".to_string(),
        }])
        .unwrap();
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &create_comment_file(
            "otheruser",
            "2024-01-01T12:00:00+00:00",
            "IC_abc",
            12345,
            "Original",
        ),
    );

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args_full(false, false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;

    assert_eq!(
        result
            .map(|_| storage.read_base_comments().unwrap())
            .unwrap(),
        Some(vec![CommentSnapshot {
            id: "IC_abc".to_string(),
            body: "Original".to_string(),
        }]),
    );
}

#[fixture]
async fn new_comment_setup(test_dir: TempDir) -> (TempDir, GitHubMockServer, IssueStorage) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .comments_after_initial_fetch(Some((
            vec![make_remote_comment(
                "testuser",
                "IC_new_comment",
                99999,
                "New comment",
            )],
            "2024-01-02T12:00:00Z",
        )))
        .build()
        .await;
    storage.save_base_comments(&[]).unwrap();
    setup_local_comment(test_dir.path(), "new_my_comment.md", "New comment");
    approve_file(&test_dir.path().join("comments/new_my_comment.md"));
    let ctx = mock.repo("owner", "repo");
    ctx.issue(123).create_comment().await;
    ctx.issue(123).get().await;
    (test_dir, mock, storage)
}

#[rstest]
#[tokio::test]
async fn test_creates_new_comment(
    #[future] new_comment_setup: (TempDir, GitHubMockServer, IssueStorage),
) {
    let (test_dir, mock, storage) = new_comment_setup.await;
    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    let new_comment_path = test_dir.path().join("comments/001_comment_99999.md");
    let comment_after_push = std::fs::read_to_string(new_comment_path).unwrap();

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            test_dir.path().join("comments/new_my_comment.md").exists(),
            comment_after_push,
        ),
        (
            Ok(()),
            false,
            formatdoc! {"
                <!-- author: testuser -->
                <!-- createdAt: 2024-01-01T12:00:00+00:00 -->
                <!-- updatedAt: 2024-01-02T12:00:00+00:00 -->
                <!-- id: IC_new_comment -->
                <!-- databaseId: 99999 -->

                New comment
            "
            },
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_does_not_delete_created_comment_on_second_push(
    #[future] new_comment_setup: (TempDir, GitHubMockServer, IssueStorage),
) {
    let (_test_dir, mock, storage) = new_comment_setup.await;
    let client = mock.client();
    let first_result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());
    let second_result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await
    .map_err(|error| error.to_string());
    let comment_requests = comment_write_requests(&mock).await;

    assert_eq!(
        (first_result, second_result, comment_requests),
        (
            Ok(()),
            Ok(()),
            vec![(
                "POST".to_string(),
                Some(serde_json::json!({"body": "New comment"})),
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_edit_others_comment_denied_without_flag(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "otheruser",
            "IC_abc",
            12345,
            "Original",
        )])
        .build()
        .await;
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &create_comment_file(
            "otheruser",
            "2024-01-01T12:00:00+00:00",
            "IC_abc",
            12345,
            "Modified",
        ),
    );

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "Cannot edit other user's comment: 001_comment_12345.md (author: otheruser). Use --edit-others to allow."
    );
}

#[rstest]
#[case::edit_other_users_comment(Some("Modified"))]
#[case::delete_other_users_comment(None)]
#[tokio::test]
async fn test_dry_run_shows_other_users_comment_changes(
    test_dir: TempDir,
    #[case] local_body: Option<&str>,
) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "otheruser",
            "IC_abc",
            12345,
            "Original",
        )])
        .build()
        .await;
    storage
        .save_base_comments(&[CommentSnapshot {
            id: "IC_abc".to_string(),
            body: "Original".to_string(),
        }])
        .unwrap();
    if let Some(body) = local_body {
        setup_local_comment(
            test_dir.path(),
            "001_comment_12345.md",
            &create_comment_file(
                "otheruser",
                "2024-01-01T12:00:00+00:00",
                "IC_abc",
                12345,
                body,
            ),
        );
    }
    let local_comment_path = storage.dir().join("comments/001_comment_12345.md");
    let local_comment_before =
        std::fs::read_to_string(&local_comment_path).map_err(|error| error.kind());
    let snapshot_before = storage.read_base_comments().unwrap();

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args_full(true, false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    let local_comment_after =
        std::fs::read_to_string(&local_comment_path).map_err(|error| error.kind());
    let snapshot_after = storage.read_base_comments().unwrap();
    let github_writes = mock
        .received_requests()
        .await
        .into_iter()
        .filter(|request| matches!(request.method.as_str(), "PATCH" | "DELETE"))
        .map(|request| (request.method.to_string(), request.url.path().to_string()))
        .collect::<Vec<_>>();

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            local_comment_after,
            snapshot_after,
            github_writes,
        ),
        (Ok(()), local_comment_before, snapshot_before, Vec::new()),
    );
}

#[rstest]
#[tokio::test]
async fn test_edit_others_comment_allowed_with_flag(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "otheruser",
            "IC_abc",
            12345,
            "Original",
        )])
        .build()
        .await;
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &create_comment_file(
            "otheruser",
            "2024-01-01T12:00:00+00:00",
            "IC_abc",
            12345,
            "Modified",
        ),
    );
    approve_file(&test_dir.path().join("comments/001_comment_12345.md"));
    let ctx = mock.repo("owner", "repo");
    ctx.comment().update().await;
    ctx.issue(123).get().await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, false, true),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_review_comment_push_refreshes_its_baseline_for_a_later_edit(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser", "IC_abc", 12345, "Original",
        )])
        .comments_after_initial_fetch(Some((
            vec![make_remote_comment(
                "testuser",
                "IC_abc",
                12345,
                "Published",
            )],
            "2024-01-02T12:00:00Z",
        )))
        .build()
        .await;
    storage
        .save_base_comments(&[CommentSnapshot {
            id: "IC_abc".to_string(),
            body: "Original".to_string(),
        }])
        .unwrap();
    let comment_path = test_dir.path().join("comments/001_comment_12345.md");
    setup_local_comment(
        test_dir.path(),
        "001_comment_12345.md",
        &create_comment_file_with_updated_at(
            "testuser",
            "2024-01-01T12:00:00+00:00",
            "2024-01-01T12:00:00+00:00",
            "IC_abc",
            12345,
            "Published",
        ),
    );
    approve_file(&comment_path);
    let remote_repo = mock.repo("owner", "repo");
    remote_repo.comment().update().await;
    remote_repo.issue(123).get().await;

    let context = IssueContext {
        owner: "owner".to_string(),
        repo_name: "repo".to_string(),
        issue_number: 123,
        storage: storage.clone(),
        current_user: "testuser".to_string(),
    };
    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        Some(ReviewDocumentPushScope::Comment { path: comment_path }),
    )
    .await;
    let mut local_comment = storage.read_comments().unwrap().remove(0);
    local_comment.body = "Revised after posting".to_string();
    let local_metadata = storage.read_metadata().unwrap();
    let remote_issue = crate::commands::gh::issue_agent::testing::factories::issue_with(|issue| {
        issue.number = 123;
        issue.title = local_metadata.title.clone();
        issue.body = Some(storage.read_body().unwrap());
    });
    let remote_comment =
        crate::commands::gh::issue_agent::testing::factories::comment_with(|comment| {
            comment.id = "IC_abc".to_string();
            comment.database_id = 12345;
            comment.author = Some(crate::commands::gh::issue_agent::models::Author {
                login: "testuser".to_string(),
            });
            comment.body = "Published".to_string();
        });
    let local_comments = [local_comment];

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            storage.read_base_comments().unwrap(),
            check_conflicts(
                &ConflictCheckInput {
                    local_metadata: &local_metadata,
                    local_body: &storage.read_body().unwrap(),
                    local_comments: &local_comments,
                    base_comments: storage.read_base_comments().unwrap().as_deref(),
                    remote_issue: &remote_issue,
                    remote_comments: &[remote_comment],
                },
                None,
            ),
        ),
        (
            Ok("https://github.com/owner/repo/issues/123#issuecomment-12345".to_string()),
            Some(vec![CommentSnapshot {
                id: "IC_abc".to_string(),
                body: "Published".to_string(),
            }]),
            vec![],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_review_new_comment_push_records_the_published_comment(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .comments_after_initial_fetch(Some((
            vec![make_remote_comment(
                "testuser",
                "IC_new_comment",
                99999,
                "New comment",
            )],
            "2024-01-02T12:00:00Z",
        )))
        .build()
        .await;
    storage.save_base_comments(&[]).unwrap();
    setup_local_comment(test_dir.path(), "new_selected.md", "New comment");
    let comment_path = test_dir.path().join("comments/new_selected.md");
    crate::infra::github::post_attempt::write(
        &test_dir
            .path()
            .join("comments/new_selected.md.post-attempt"),
        &PostAttempt {
            started_at: chrono::DateTime::parse_from_rfc3339("2024-01-01T12:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
            body: "New comment".to_owned(),
        },
    )
    .unwrap();
    approve_file(&comment_path);
    let remote_repo = mock.repo("owner", "repo");
    remote_repo.issue(123).create_comment().await;

    let context = IssueContext {
        owner: "owner".to_string(),
        repo_name: "repo".to_string(),
        issue_number: 123,
        storage: storage.clone(),
        current_user: "testuser".to_string(),
    };
    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        Some(ReviewDocumentPushScope::Comment { path: comment_path }),
    )
    .await;

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            storage.read_base_comments().unwrap(),
            storage.dir().join("comments/new_selected.md").exists(),
            storage
                .dir()
                .join("comments/new_selected.md.post-attempt")
                .exists(),
        ),
        (
            Ok("https://github.com/owner/repo/issues/123#issuecomment-99999".to_string()),
            Some(vec![CommentSnapshot {
                id: "IC_new_comment".to_string(),
                body: "New comment".to_string(),
            }]),
            false,
            false,
        ),
    );
}

#[rstest]
#[case::cli(false)]
#[case::watch_web(true)]
#[tokio::test]
async fn retry_after_reloading_adopts_a_posted_comment(
    test_dir: TempDir,
    #[case] use_watch_web_scope: bool,
) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser",
            "IC_posted",
            99999,
            "New comment",
        )])
        .build()
        .await;
    storage.save_base_comments(&[]).unwrap();
    let comment_path = test_dir.path().join("comments/new_reloaded_comment.md");
    setup_local_comment(test_dir.path(), "new_reloaded_comment.md", "New comment");
    let attempt_path = test_dir
        .path()
        .join("comments/new_reloaded_comment.md.post-attempt");
    crate::infra::github::post_attempt::write(
        &attempt_path,
        &PostAttempt {
            started_at: chrono::DateTime::parse_from_rfc3339("2024-01-01T12:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
            body: "New comment".to_owned(),
        },
    )
    .unwrap();
    approve_file(&comment_path);
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage: storage.clone(),
        current_user: "testuser".to_owned(),
    };
    let scope = use_watch_web_scope.then_some(ReviewDocumentPushScope::Comment {
        path: comment_path.clone(),
    });

    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        scope,
    )
    .await
    .map_err(|error| error.to_string());
    let third_result = if use_watch_web_scope {
        None
    } else {
        Some(
            run_with_context(
                &make_args(false, false, false),
                &context,
                &mock.client(),
                None,
            )
            .await
            .map(drop)
            .map_err(|error| error.to_string()),
        )
    };
    let writes = mutation_requests(&mock).await;
    let local_comments = storage
        .read_comments()
        .unwrap()
        .into_iter()
        .map(|comment| (comment.filename, comment.metadata.id, comment.body))
        .collect::<Vec<_>>();

    assert_eq!(
        (
            result,
            third_result,
            writes,
            comment_path.exists(),
            attempt_path.exists(),
            local_comments,
            storage.read_base_comments().unwrap(),
        ),
        (
            Ok("https://github.com/owner/repo/issues/123#issuecomment-99999".to_owned()),
            (!use_watch_web_scope).then_some(Ok(())),
            Vec::new(),
            false,
            false,
            vec![(
                "001_comment_99999.md".to_owned(),
                Some("IC_posted".to_owned()),
                "New comment".to_owned(),
            )],
            Some(vec![CommentSnapshot {
                id: "IC_posted".to_owned(),
                body: "New comment".to_owned(),
            }]),
        ),
    );
}

#[rstest]
#[case::cli(false)]
#[case::watch_web(true)]
#[tokio::test]
async fn retry_after_a_lost_comment_response_adopts_the_post_without_reposting(
    test_dir: TempDir,
    #[case] use_watch_web_scope: bool,
) {
    let filler_ids: Vec<_> = (0..100)
        .map(|index| format!("IC_earlier_{index}"))
        .collect();
    let mut posted_comments: Vec<_> = filler_ids
        .iter()
        .enumerate()
        .map(|(index, id)| make_remote_comment("otheruser", id, index as i64, "Earlier comment"))
        .collect();
    posted_comments.push(make_remote_comment(
        "testuser",
        "IC_posted",
        99999,
        "New comment",
    ));
    let (mock, storage) = TestSetup::new(test_dir.path())
        .comments_after_initial_fetch(Some((posted_comments, "2024-01-01T12:00:01Z")))
        .comments_after_initial_fetch_created_at(Some("2099-01-01T12:00:00Z"))
        .build()
        .await;
    mock.repo("owner", "repo")
        .issue(123)
        .create_comment_error(500)
        .await;
    storage.save_base_comments(&[]).unwrap();
    setup_local_comment(test_dir.path(), "new_lost_response.md", "New comment");
    let comment_path = test_dir.path().join("comments/new_lost_response.md");
    approve_file(&comment_path);
    let attempt_path = test_dir
        .path()
        .join("comments/new_lost_response.md.post-attempt");
    let scope = || {
        use_watch_web_scope.then(|| ReviewDocumentPushScope::Comment {
            path: comment_path.clone(),
        })
    };
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage: storage.clone(),
        current_user: "testuser".to_owned(),
    };

    let first_result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        scope(),
    )
    .await
    .map_err(|error| error.to_string());
    let mut attempt_after_error =
        crate::infra::github::post_attempt::read::<PostAttempt>(&attempt_path).unwrap();
    if let Some(attempt) = &mut attempt_after_error {
        attempt.started_at = chrono::DateTime::parse_from_rfc3339("2024-01-01T12:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
    }
    let second_result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        scope(),
    )
    .await
    .map_err(|error| error.to_string());
    let posts = mock
        .received_requests()
        .await
        .into_iter()
        .filter(|request| {
            request.method.as_str() == "POST"
                && request.url.path() == "/repos/owner/repo/issues/123/comments"
        })
        .count();
    let expected_base_comments = if use_watch_web_scope {
        vec![CommentSnapshot {
            id: "IC_posted".to_owned(),
            body: "New comment".to_owned(),
        }]
    } else {
        filler_ids
            .iter()
            .map(|id| CommentSnapshot {
                id: id.clone(),
                body: "Earlier comment".to_owned(),
            })
            .chain([CommentSnapshot {
                id: "IC_posted".to_owned(),
                body: "New comment".to_owned(),
            }])
            .collect()
    };

    assert_eq!(
        (
            first_result.is_err(),
            attempt_after_error,
            second_result,
            posts,
            comment_path.exists(),
            attempt_path.exists(),
            storage.read_base_comments().unwrap(),
        ),
        (
            true,
            Some(PostAttempt {
                started_at: chrono::DateTime::parse_from_rfc3339("2024-01-01T12:00:00Z")
                    .unwrap()
                    .with_timezone(&chrono::Utc),
                body: "New comment".to_owned(),
            }),
            Ok("https://github.com/owner/repo/issues/123#issuecomment-99999".to_owned()),
            1,
            false,
            false,
            Some(expected_base_comments),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn retry_posts_a_comment_when_the_previous_attempt_is_not_remote(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    storage.save_base_comments(&[]).unwrap();
    setup_local_comment(test_dir.path(), "new_not_delivered.md", "New comment");
    let comment_path = test_dir.path().join("comments/new_not_delivered.md");
    let attempt_path = comment_path.with_file_name("new_not_delivered.md.post-attempt");
    crate::infra::github::post_attempt::write(
        &attempt_path,
        &PostAttempt {
            started_at: chrono::DateTime::parse_from_rfc3339("2024-01-01T12:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
            body: "New comment".to_owned(),
        },
    )
    .unwrap();
    approve_file(&comment_path);
    mock.repo("owner", "repo").issue(123).create_comment().await;
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage: storage.clone(),
        current_user: "testuser".to_owned(),
    };

    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        None,
    )
    .await
    .map(drop)
    .map_err(|error| error.to_string());
    let posts = mutation_requests(&mock).await;

    assert_eq!(
        (
            result,
            posts,
            comment_path.exists(),
            attempt_path.exists(),
            storage.read_base_comments().unwrap(),
        ),
        (
            Ok(()),
            vec![(
                "POST".to_string(),
                "/repos/owner/repo/issues/123/comments".to_string(),
            )],
            false,
            false,
            Some(vec![]),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn malformed_comment_post_attempt_stops_before_posting(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path()).build().await;
    setup_local_comment(test_dir.path(), "new_corrupt.md", "New comment");
    let comment_path = test_dir.path().join("comments/new_corrupt.md");
    let attempt_path = comment_path.with_file_name("new_corrupt.md.post-attempt");
    std::fs::write(&attempt_path, "{").unwrap();
    mock.repo("owner", "repo").issue(123).create_comment().await;
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage,
        current_user: "testuser".to_owned(),
    };

    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        None,
    )
    .await;
    let posts = mutation_requests(&mock).await;

    assert_eq!(
        (
            result.is_err(),
            posts,
            comment_path.exists(),
            attempt_path.exists(),
        ),
        (true, vec![], true, true),
    );
}

#[rstest]
#[tokio::test]
async fn edited_comment_after_a_posted_attempt_stops_with_the_post_url(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser",
            "IC_posted",
            99999,
            "Original comment",
        )])
        .build()
        .await;
    setup_local_comment(test_dir.path(), "new_edited_comment.md", "Changed comment");
    let attempt_path = test_dir
        .path()
        .join("comments/new_edited_comment.md.post-attempt");
    crate::infra::github::post_attempt::write(
        &attempt_path,
        &PostAttempt {
            started_at: chrono::DateTime::parse_from_rfc3339("2024-01-01T12:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
            body: "Original comment".to_owned(),
        },
    )
    .unwrap();
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage,
        current_user: "testuser".to_owned(),
    };

    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        None,
    )
    .await
    .map_err(|error| error.to_string());
    let writes = mutation_requests(&mock).await;

    assert_eq!(
        (
            result,
            writes,
            attempt_path.exists(),
        ),
        (
            Err("The previous comment was already posted (https://github.com/owner/repo/issues/123#issuecomment-99999), but its draft has changed. Run 'a gh issue-agent pull 123 -R owner/repo', move the desired edits into the fetched numbered comment file, and delete the new_*.md draft to continue editing it. Run this command again without pulling to post a separate comment.".to_owned()),
            Vec::new(),
            false,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn test_updates_metadata_after_push(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_ts("2024-01-02T00:00:00+00:00")
        .local_ts("2024-01-01T00:00:00+00:00")
        .local_title("Old Title")
        .remote_title("New Title")
        .build()
        .await;
    // Local title differs from remote, so we need issue update mock
    let ctx = mock.repo("owner", "repo");
    ctx.issue(123).update().await;
    // issue.get() is already called by TestSetup for initial fetch,
    // and will be called again after push to refresh metadata

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(false, true, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());

    // After push, issue.md should be updated with new frontmatter from mock response
    // Parse the frontmatter to verify it contains proper structure
    let issue_content = storage.read_issue().expect("should read issue");
    // Verify readonly metadata is present with expected fields
    assert!(!issue_content.frontmatter.readonly.updated_at.is_empty());
    assert_eq!(issue_content.frontmatter.readonly.number, 123);
}

// Comment deletion tests
#[rstest]
#[tokio::test]
async fn test_delete_comment_denied_without_flag(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser", "IC_abc", 12345, "Original",
        )])
        .build()
        .await;
    // Don't create local comment file - simulating deletion

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args_full(false, false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "Cannot delete comment (database_id: 12345). Use --allow-delete to allow."
    );
}

#[rstest]
#[tokio::test]
async fn test_delete_comment_allowed_with_flag(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "testuser", "IC_abc", 12345, "Original",
        )])
        .build()
        .await;
    // Don't create local comment file - simulating deletion
    let ctx = mock.repo("owner", "repo");
    ctx.comment().delete().await;
    ctx.issue(123).get().await;

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args_full(false, false, false, true),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert!(result.is_ok());
}

#[rstest]
#[tokio::test]
async fn test_delete_others_comment_requires_allow_delete(test_dir: TempDir) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .remote_comments(vec![make_remote_comment(
            "otheruser",
            "IC_abc",
            12345,
            "Original",
        )])
        .build()
        .await;
    // Don't create local comment file - simulating deletion

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args_full(false, false, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "Cannot delete other user's comment (database_id: 12345, author: otheruser). Use --allow-delete to allow."
    );
}

// Approval check tests
#[rstest]
#[case::fails_without_approval(false, false)]
#[case::dry_run_skips_approval_check(true, true)]
#[tokio::test]
async fn test_push_approval_check(
    test_dir: TempDir,
    #[case] dry_run: bool,
    #[case] should_succeed: bool,
) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_body("Changed body")
        .remote_body("Original body")
        .build()
        .await;

    // Drop the approval record for issue.md that TestSetup creates so the
    // approval check sees this document as unapproved.
    crate::shared::testing::init_approval_dir();
    let _ =
        crate::shared::human_in_the_loop::ApprovalManager::new(&test_dir.path().join("issue.md"))
            .remove();

    let client = mock.client();
    let result = run_with_client_and_storage(
        &make_args(dry_run, false, false),
        &client,
        &storage,
        "testuser",
    )
    .await;

    if should_succeed {
        assert!(
            result.is_ok(),
            "push should succeed but failed: {:?}",
            result.err()
        );
    } else {
        let err = result.expect_err("push should fail without approval");
        assert!(
            err.to_string().contains("not been approved"),
            "Expected approval error, got: {}",
            err
        );
    }
}

// Test run_with_client_and_storage rejects NewIssuePath
// Uses a directory without issue.md frontmatter so parse_target returns NewIssuePath
#[rstest]
#[tokio::test]
async fn test_rejects_new_issue_path() {
    let temp_dir = TempDir::new().unwrap();
    // Create a directory without issue.md (or with non-frontmatter issue.md)
    // so that parse_target returns NewIssuePath
    let new_dir = temp_dir.path().join("new");
    std::fs::create_dir_all(&new_dir).unwrap();

    let mock = crate::infra::github::GitHubMockServer::start().await;
    let storage =
        crate::commands::gh::issue_agent::storage::IssueStorage::from_dir(temp_dir.path());
    let args = PushArgs {
        target: new_dir.to_string_lossy().to_string(),
        repo: Some("owner/repo".to_string()),
        dry_run: false,
        force: false,
        edit_others: false,
        allow_delete: false,
    };

    let client = mock.client();
    let result = run_with_client_and_storage(&args, &client, &storage, "testuser").await;

    let err = result.expect_err("should fail for new issue path");
    assert_eq!(
        err.to_string(),
        "run_with_client_and_storage does not support new issue creation"
    );
}

#[rstest]
#[case::updated_issue_body(
    "issue.md",
    |path| ReviewDocumentPushScope::IssueBody { path },
    ("PATCH", "/repos/owner/repo/issues/123"),
)]
#[case::posted_comment_not_returned_by_github(
    "comments/new_unlisted.md",
    |path| ReviewDocumentPushScope::Comment { path },
    ("POST", "/repos/owner/repo/issues/123/comments"),
)]
#[tokio::test]
async fn review_push_without_an_identified_comment_returns_the_issue_url(
    test_dir: TempDir,
    #[case] document: &str,
    #[case] scope: fn(PathBuf) -> ReviewDocumentPushScope,
    #[case] write: (&str, &str),
) {
    let (mock, storage) = TestSetup::new(test_dir.path())
        .local_body("Local")
        .remote_body("Remote")
        .build()
        .await;
    storage.save_base_comments(&[]).unwrap();
    setup_local_comment(test_dir.path(), "new_unlisted.md", "New comment");
    let document_path = storage.dir().join(document);
    approve_file(&document_path);
    let repo = mock.repo("owner", "repo");
    repo.issue(123).update().await;
    repo.issue(123).get().await;
    repo.issue(123).create_comment().await;
    let context = IssueContext {
        owner: "owner".to_owned(),
        repo_name: "repo".to_owned(),
        issue_number: 123,
        storage,
        current_user: "testuser".to_owned(),
    };

    let result = run_with_context(
        &make_args(false, false, false),
        &context,
        &mock.client(),
        Some(scope(document_path)),
    )
    .await
    .map_err(|error| error.to_string());
    let writes = mutation_requests(&mock).await;

    assert_eq!(
        (result, writes),
        (
            Ok("https://github.com/owner/repo/issues/123".to_owned()),
            vec![(write.0.to_owned(), write.1.to_owned())],
        ),
    );
}
