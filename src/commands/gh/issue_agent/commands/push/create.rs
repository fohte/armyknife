//! Create new issue from local directory.

use std::path::{Path, PathBuf};

use anyhow::Context as _;

mod attempt;
use super::PushArgs;
use super::changeset::{ChangeSet, DetectOptions, IssueAddress, LocalState, RemoteState};
use crate::commands::gh::issue_agent::commands::common;
use crate::commands::gh::issue_agent::models::{
    EditableIssueFields, Issue, IssueFrontmatter, IssueMetadata, NewIssue,
};
use crate::commands::gh::issue_agent::storage::{IssueContent, IssueStorage};
use crate::infra::git::parse_repo;
use crate::infra::github::GitHubClient;
use crate::shared::human_in_the_loop::{
    ApprovalManager, ReviewDocumentAction, ReviewDocumentActionOutcome, successful_action_result,
};

/// Run create for new issue.
pub async fn run_create(args: &PushArgs, path: PathBuf) -> anyhow::Result<()> {
    let client = GitHubClient::get()?;
    run_create_with_client(args, path, client).await
}

/// Run create with an injected client (for testing).
pub async fn run_create_with_client(
    args: &PushArgs,
    path: PathBuf,
    client: impl std::ops::Deref<Target = GitHubClient>,
) -> anyhow::Result<()> {
    // Creating from watch-web moves issue.md away and leaves its result behind.
    if let Some(result) =
        successful_action_result(&path.join("issue.md"), ReviewDocumentAction::CreateIssue)?
    {
        result.print_for_agent();
        return Ok(());
    }

    let client = &*client;
    // Get repo from path or -R option
    let repo = get_repo_from_path_or_arg(&path, &args.repo)?;
    let (owner, repo_name) = parse_repo(&repo)?;
    let new_issue = read_draft(&path)?;

    // Display what will be created
    display_new_issue(&new_issue);

    if args.dry_run {
        println!();
        println!("[dry-run] Would create issue. Run without --dry-run to create.");
        return Ok(());
    }

    let created = create_from_draft(client, &path, &owner, &repo_name, &new_issue).await?;
    let new_dir = created.local_dir?;

    // Success message
    println!();
    println!("Done! Created issue {owner}/{repo_name}#{}", created.number);
    println!();
    println!("Local files moved to: {}/", new_dir.display());
    println!("View on GitHub: {}", created.url);

    Ok(())
}

/// Create the issue for a draft approved on the watch-web review screen and
/// return the message describing the result and the issue URL.
pub(crate) async fn create_review_document_issue(
    client: &GitHubClient,
    document_path: &Path,
    repo: &str,
) -> anyhow::Result<ReviewDocumentActionOutcome> {
    let draft_dir = document_path
        .parent()
        .context("Cannot determine the draft directory")?;
    let (owner, repo_name) = parse_repo(repo)?;
    let new_issue = read_draft(draft_dir)?;
    let created = create_from_draft(client, draft_dir, &owner, &repo_name, &new_issue).await?;
    // A failed action is retried from the review screen, which would create the
    // same issue again, so failures after creation are reported as a success.
    let message = match created.local_dir {
        Ok(_) => created.url.clone(),
        Err(error) => {
            tracing::warn!(%error, "issue created but a later step failed");
            format!("{}\n{error:#}", created.url)
        }
    };
    Ok(ReviewDocumentActionOutcome {
        message,
        url: created.url,
    })
}

fn read_draft(draft_dir: &Path) -> anyhow::Result<NewIssue> {
    let issue_md_path = draft_dir.join("issue.md");
    if !issue_md_path.exists() {
        anyhow::bail!(
            "issue.md not found in {}. Create it with frontmatter and content.",
            draft_dir.display()
        );
    }

    let content = std::fs::read_to_string(&issue_md_path)?;
    NewIssue::parse(&content).map_err(|e| anyhow::anyhow!("Failed to parse issue.md: {e}"))
}

struct CreatedIssue {
    number: i64,
    url: String,
    /// Where the draft moved to, or why the steps after creation failed.
    local_dir: anyhow::Result<PathBuf>,
}

/// An `Err` does not rule out that the issue exists on GitHub.
async fn create_from_draft(
    client: &GitHubClient,
    draft_dir: &Path,
    owner: &str,
    repo_name: &str,
    new_issue: &NewIssue,
) -> anyhow::Result<CreatedIssue> {
    let issue_md_path = draft_dir.join("issue.md");
    let approval = ApprovalManager::new(&issue_md_path);
    super::verify_approval_paths(std::slice::from_ref(&issue_md_path))?;

    let attempt_path = attempt::attempt_path(&issue_md_path);
    let (created, base_issue) =
        attempt::create_or_recover(client, owner, repo_name, &issue_md_path, new_issue).await?;

    // Consume approval before local sync can fail, or another approved retry could duplicate the issue.
    let _ = approval.remove();
    if let Err(error) = attempt::remove_attempt(&attempt_path) {
        tracing::warn!(%error, "issue exists but failed to remove create attempt record");
    }

    let number = created.number;
    let mut move_started = false;
    let local_dir = sync_draft(
        client,
        draft_dir,
        owner,
        repo_name,
        new_issue,
        created,
        SyncDraftOptions {
            base_issue: base_issue.as_ref(),
            move_started: &mut move_started,
        },
    )
    .await
    .map_err(|error| {
        // Pull takes a moved draft for unsent edits and refuses to replace it.
        let force = if move_started { " --force" } else { "" };
        anyhow::anyhow!(
            "Issue #{number} created on GitHub, but {error:#}. \
             Run 'a gh issue-agent pull{force} {number} -R {owner}/{repo_name}' to fetch it."
        )
    });
    Ok(CreatedIssue {
        number,
        url: format!("https://github.com/{owner}/{repo_name}/issues/{number}"),
        local_dir,
    })
}

struct SyncDraftOptions<'a> {
    base_issue: Option<&'a IssueContent>,
    move_started: &'a mut bool,
}

/// Apply what the create API could not and move the draft to its issue directory.
async fn sync_draft(
    client: &GitHubClient,
    draft_dir: &Path,
    owner: &str,
    repo_name: &str,
    new_issue: &NewIssue,
    created: Issue,
    options: SyncDraftOptions<'_>,
) -> anyhow::Result<PathBuf> {
    let SyncDraftOptions {
        base_issue,
        move_started,
    } = options;
    let issue_number = u64::try_from(created.number).context("invalid issue number returned")?;

    // Reuse the edit path to apply the fields the create API does not accept
    // (currently parent/sub-issue refs).
    let local_metadata = build_local_metadata(new_issue, &created);
    let local_state = LocalState {
        metadata: &local_metadata,
        body: &new_issue.body,
        comments: &[],
        base_comments: None,
    };
    let remote_state = RemoteState {
        issue: &created,
        comments: &[],
    };
    let detect_options = DetectOptions {
        // No comment work happens on create, so these flags are placeholders.
        current_user: "",
        edit_others: false,
        allow_delete: false,
        post_attempts: &std::collections::HashMap::new(),
    };
    let changeset =
        ChangeSet::detect_with_base(&local_state, &remote_state, &detect_options, base_issue)?;

    // A relative path such as `.` has no parent to move into.
    let draft_dir = std::path::absolute(draft_dir)?;
    let new_dir = draft_dir
        .parent()
        .context("cannot determine parent directory")?
        .join(issue_number.to_string());
    if new_dir.exists() {
        anyhow::bail!(
            "directory '{}' already exists locally (remove or rename it)",
            new_dir.display()
        );
    }
    move_draft(&draft_dir, &new_dir, move_started).context("failed to move local files")?;

    let storage = IssueStorage::from_dir(&new_dir);
    if changeset.has_changes() {
        changeset
            .apply(
                client,
                IssueAddress {
                    owner,
                    repo: repo_name,
                    number: issue_number,
                },
                &storage,
                &created,
                true,
            )
            .await
            .context("failed to apply the remaining fields")?;
    }

    // Re-fetch when apply established new parent/sub links so the saved
    // frontmatter mirrors the post-link remote state.
    let final_issue = if changeset.has_changes() {
        common::fetch_issue_with_sub_issues(client, owner, repo_name, issue_number)
            .await
            .context("failed to re-fetch the issue")?
    } else {
        created
    };

    storage
        .save_issue(&IssueFrontmatter::from_issue(&final_issue), &new_issue.body)
        .context("failed to save metadata")?;

    Ok(new_dir)
}

/// Move the draft's files one by one. Files named `issue.md.*` belong to the
/// review waiting on the draft path, so they stay where it looks for them.
fn move_draft(draft_dir: &Path, new_dir: &Path, started: &mut bool) -> std::io::Result<()> {
    let entries = std::fs::read_dir(draft_dir)?.collect::<std::io::Result<Vec<_>>>()?;
    std::fs::create_dir(new_dir)?;
    *started = true;
    for entry in entries {
        let name = entry.file_name();
        if !name.as_encoded_bytes().starts_with(b"issue.md.") {
            std::fs::rename(entry.path(), new_dir.join(name))?;
        }
    }
    // Fails, leaving the directory in place, while sidecar files remain.
    let _ = std::fs::remove_dir(draft_dir);
    Ok(())
}

/// Build the local-side `IssueMetadata` used by `ChangeSet::detect`.
///
/// Editable fields come from the user's `NewIssue`, server-managed fields
/// (number, state, timestamps, author) come from the freshly created remote
/// issue. The result represents "what the user wants the issue to be" so
/// that diffing against the remote surfaces only the fields the create API
/// could not handle.
fn build_local_metadata(new_issue: &NewIssue, created: &Issue) -> IssueMetadata {
    let EditableIssueFields {
        title,
        labels,
        assignees,
        milestone,
        parent_issue,
        sub_issues,
    } = new_issue.frontmatter.fields.clone();
    IssueMetadata {
        number: created.number,
        title,
        state: created.state.clone(),
        labels,
        assignees,
        milestone,
        author: created
            .author
            .as_ref()
            .map(|a| a.login.clone())
            .unwrap_or_default(),
        created_at: created.created_at.to_rfc3339(),
        updated_at: created.updated_at.to_rfc3339(),
        last_edited_at: created.last_edited_at.map(|dt| dt.to_rfc3339()),
        parent_issue,
        sub_issues,
    }
}

/// Get repository from path structure or -R argument.
fn get_repo_from_path_or_arg(path: &Path, repo_arg: &Option<String>) -> anyhow::Result<String> {
    if let Some(repo) = repo_arg {
        return Ok(repo.clone());
    }

    get_repo_from_path_or_arg_with_cache_root(path, &crate::shared::cache::issue_agent_dir())
}

fn get_repo_from_path_or_arg_with_cache_root(
    path: &Path,
    cache_root: &Path,
) -> anyhow::Result<String> {
    if let (Ok(path), Ok(cache_root)) = (path.canonicalize(), cache_root.canonicalize())
        && let Ok(relative) = path.strip_prefix(cache_root)
    {
        let components = relative
            .components()
            .filter_map(|component| component.as_os_str().to_str())
            .collect::<Vec<_>>();
        if let [owner, repo, directory] = components.as_slice()
            && directory.parse::<u64>().is_err()
        {
            return Ok(format!("{owner}/{repo}"));
        }
    }

    // Try to extract owner/repo from path structure:
    // Expected: .../{owner}/{repo}/new/
    if path.file_name().is_some_and(|name| name == "new")
        && let Some(repo_dir) = path.parent()
        && let (Some(repo_name), Some(owner_name)) = (
            repo_dir.file_name(),
            repo_dir.parent().and_then(|p| p.file_name()),
        )
    {
        let repo = repo_name.to_string_lossy();
        let owner = owner_name.to_string_lossy();
        return Ok(format!("{}/{}", owner, repo));
    }

    anyhow::bail!(
        "Cannot determine repository from path '{}'. Use -R owner/repo to specify.",
        path.display()
    )
}

/// Display the new issue that will be created.
fn display_new_issue(issue: &NewIssue) {
    println!("=== New Issue ===");
    println!();
    println!("Title: {}", issue.title());
    println!();

    let has_metadata = !issue.labels().is_empty()
        || !issue.assignees().is_empty()
        || issue.parent_issue().is_some()
        || !issue.sub_issues().is_empty();

    if !issue.labels().is_empty() {
        println!("Labels: {}", issue.labels().join(", "));
    }
    if !issue.assignees().is_empty() {
        println!("Assignees: {}", issue.assignees().join(", "));
    }
    if let Some(parent) = issue.parent_issue() {
        println!("Parent issue: {}", parent);
    }
    if !issue.sub_issues().is_empty() {
        println!("Sub-issues: {}", issue.sub_issues().join(", "));
    }

    if has_metadata {
        println!();
    }

    println!("Body:");
    println!("---");
    if issue.body.is_empty() {
        println!("(empty)");
    } else {
        println!("{}", issue.body);
    }
    println!("---");
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::rstest;
    use tempfile::TempDir;

    mod run_create_tests {
        use super::*;
        use crate::commands::gh::issue_agent::commands::test_helpers::approve_file;
        use crate::infra::github::GitHubMockServer;
        use crate::infra::github::mock::RemoteCreatedIssue;
        use crate::shared::human_in_the_loop::{
            ReviewDocumentActionResult, document_hash_for_content, save_action_result,
        };
        use indoc::formatdoc;

        const REVIEWED_DRAFT: &str = indoc! {"
            ---
            title: Review Screen Issue
            submit: true
            ---

            Body.
        "};

        /// Mock server which answers the create request with issue `number`.
        async fn mock_create(number: u64, body: &str) -> GitHubMockServer {
            let mock = GitHubMockServer::start().await;
            mock.repo("owner", "repo")
                .issue(number)
                .title("Review Screen Issue")
                .body(body)
                .labels(vec![])
                .create()
                .await;
            mock
        }

        async fn mock_lost_create_response() -> GitHubMockServer {
            let mock = GitHubMockServer::start().await;
            mock.repo("owner", "repo")
                .issue(42)
                .title("Review Screen Issue")
                .body("Body.")
                .create_error(502)
                .await;
            mock.repo("owner", "repo")
                .issue(42)
                .title("Review Screen Issue")
                .body("Body.\n")
                .labels(vec!["server-label"])
                .get()
                .await;
            mock
        }

        fn matching_recent_issue(created_at: &str) -> [RemoteCreatedIssue<'_>; 1] {
            [RemoteCreatedIssue {
                number: 42,
                title: "Review Screen Issue",
                body: "Body.\n",
                created_at,
                viewer_did_author: true,
            }]
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_from_named_cache_draft() {
            let temp = TempDir::new().unwrap();
            let cache_home = temp.path().to_string_lossy().into_owned();
            temp_env::async_with_vars([("XDG_CACHE_HOME", Some(cache_home.as_str()))], async {
                let owner = "example-org";
                let repo = "example-repo";
                let cache_owner = crate::shared::cache::issue_agent_dir().join(owner);
                let _cleanup = CachePathCleanup(cache_owner.clone());
                let draft_dir = cache_owner.join(repo).join("draft-slug");
                std::fs::create_dir_all(&draft_dir).unwrap();
                write_issue_md(
                    &draft_dir,
                    indoc! {"
                            ---
                            title: Named Cache Draft
                            submit: true
                            ---

                            Body.
                        "},
                );
                crate::commands::gh::issue_agent::commands::test_helpers::approve_file(
                    &draft_dir.join("issue.md"),
                );

                let mock = GitHubMockServer::start().await;
                mock.repo(owner, repo)
                    .issue(42)
                    .title("Named Cache Draft")
                    .body("Body.\n")
                    .labels(vec![])
                    .create_matching_body(serde_json::json!({
                        "title": "Named Cache Draft",
                        "body": "Body.",
                    }))
                    .await;

                let client = mock.client();
                let args = make_args(None, false);
                let result = run_create_with_client(&args, draft_dir.clone(), &client).await;

                assert!(result.is_ok());
                assert!(cache_owner.join(repo).join("42").exists());
                assert!(!draft_dir.exists());
            })
            .await;
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_dry_run_from_named_cache_draft() {
            let temp = TempDir::new().unwrap();
            let cache_home = temp.path().to_string_lossy().into_owned();
            temp_env::async_with_vars([("XDG_CACHE_HOME", Some(cache_home.as_str()))], async {
                let cache_owner = crate::shared::cache::issue_agent_dir().join("example-org");
                let _cleanup = CachePathCleanup(cache_owner.clone());
                let draft_dir = cache_owner.join("example-repo").join("draft-slug");
                std::fs::create_dir_all(&draft_dir).unwrap();
                write_issue_md(
                    &draft_dir,
                    indoc! {"
                            ---
                            title: Dry Run Draft
                            ---

                            Body.
                        "},
                );

                let mock = GitHubMockServer::start().await;
                let client = mock.client();
                let args = make_args(None, true);
                let result = run_create_with_client(&args, draft_dir.clone(), &client).await;

                assert!(result.is_ok());
                assert!(draft_dir.exists());
            })
            .await;
        }

        /// Names of the entries in `dir`, sorted.
        fn file_names(dir: &Path) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn make_args(repo: Option<String>, dry_run: bool) -> PushArgs {
            PushArgs {
                target: String::new(), // not used in run_create_with_client
                repo,
                dry_run,
                force: false,
                edit_others: false,
                allow_delete: false,
            }
        }

        fn setup_new_issue_dir(base: &Path) -> PathBuf {
            let new_dir = base.join("owner").join("repo").join("new");
            std::fs::create_dir_all(&new_dir).unwrap();
            new_dir
        }

        fn write_issue_md(dir: &Path, content: &str) {
            std::fs::write(dir.join("issue.md"), content).unwrap();
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_success() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Test Issue
                    labels: [bug]
                    assignees: [testuser]
                    submit: true
                    ---

                    This is the body.
                "},
            );
            crate::commands::gh::issue_agent::commands::test_helpers::approve_file(
                &new_dir.join("issue.md"),
            );

            let mock = GitHubMockServer::start().await;
            mock.repo("owner", "repo")
                .issue(42)
                .title("Test Issue")
                .body("This is the body.\n")
                .labels(vec!["bug"])
                .assignees(vec!["testuser"])
                .create_matching_body(serde_json::json!({
                    "title": "Test Issue",
                    "body": "This is the body.",
                    "labels": ["bug"],
                    "assignees": ["testuser"],
                }))
                .await;

            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            assert!(result.is_ok());

            // Verify directory was renamed
            let renamed_dir = temp.path().join("owner").join("repo").join("42");
            assert!(renamed_dir.exists());
            assert!(!new_dir.exists());
            assert!(!ApprovalManager::new(&new_dir.join("issue.md")).exists());

            // Verify issue.md with frontmatter was saved
            let issue_md = std::fs::read_to_string(renamed_dir.join("issue.md")).unwrap();
            assert_eq!(
                issue_md,
                indoc! {"
                    ---
                    title: Test Issue
                    labels:
                    - bug
                    assignees:
                    - testuser
                    milestone: null
                    submit: false
                    readonly:
                      number: 42
                      state: OPEN
                      author: testuser
                      createdAt: 2024-01-01T00:00:00+00:00
                      updatedAt: 2024-01-02T00:00:00+00:00
                    ---

                    This is the body.
                "}
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_retry_adopts_issue_after_lost_response() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, REVIEWED_DRAFT);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let args = make_args(None, false);
            let first_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            let attempt_path = attempt::attempt_path(&issue_md_path);
            let attempt: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&attempt_path).unwrap()).unwrap();
            let started_at =
                chrono::DateTime::parse_from_rfc3339(attempt["started_at"].as_str().unwrap())
                    .unwrap();
            let created_at = (started_at - chrono::Duration::seconds(30))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let recent_issue = matching_recent_issue(&created_at);
            mock.graphql_recent_created_issues(&recent_issue).await;
            let retry_result = run_create_with_client(&args, new_dir.clone(), &client).await;

            let saved_issue = IssueStorage::from_dir(temp.path().join("owner/repo/42"))
                .read_issue()
                .unwrap();
            let requests = mock.received_requests().await;
            assert_eq!(
                (
                    first_result.is_err(),
                    retry_result.is_ok(),
                    attempt_path.exists(),
                    saved_issue,
                    requests
                        .iter()
                        .filter(|request| request.url.path() == "/repos/owner/repo/issues")
                        .count(),
                    requests
                        .iter()
                        .filter(|request| request.url.path() == "/graphql")
                        .count(),
                ),
                (
                    true,
                    true,
                    false,
                    IssueContent {
                        frontmatter: IssueFrontmatter {
                            fields: EditableIssueFields {
                                title: "Review Screen Issue".to_string(),
                                labels: vec!["server-label".to_string()],
                                assignees: vec![],
                                milestone: None,
                                parent_issue: None,
                                sub_issues: vec![],
                            },
                            submit: false,
                            readonly: crate::commands::gh::issue_agent::models::ReadonlyMetadata {
                                number: 42,
                                state: "OPEN".to_string(),
                                author: "testuser".to_string(),
                                created_at: "2024-01-01T00:00:00+00:00".to_string(),
                                updated_at: "2024-01-02T00:00:00+00:00".to_string(),
                                last_edited_at: None,
                            },
                        },
                        body: "Body.".to_string(),
                    },
                    1,
                    2,
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_review_document_issue_retry_adopts_issue_after_lost_response() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, REVIEWED_DRAFT);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let first_result =
                create_review_document_issue(&client, &issue_md_path, "owner/repo").await;
            let created_at = chrono::Utc::now().to_rfc3339();
            let recent_issue = matching_recent_issue(&created_at);
            mock.graphql_recent_created_issues(&recent_issue).await;
            let retry_result = create_review_document_issue(&client, &issue_md_path, "owner/repo")
                .await
                .map_err(|error| error.to_string());

            let requests = mock.received_requests().await;
            assert_eq!(
                (
                    first_result.is_err(),
                    retry_result,
                    attempt::attempt_path(&issue_md_path).exists(),
                    requests
                        .iter()
                        .filter(|request| request.url.path() == "/repos/owner/repo/issues")
                        .count(),
                ),
                (
                    true,
                    Ok(ReviewDocumentActionOutcome {
                        message: "https://github.com/owner/repo/issues/42".to_string(),
                        url: "https://github.com/owner/repo/issues/42".to_string(),
                    }),
                    false,
                    1,
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_retry_keeps_attempt_when_lookup_fails() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, REVIEWED_DRAFT);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let args = make_args(None, false);
            let _ = run_create_with_client(&args, new_dir.clone(), &client).await;
            mock.graphql_recent_created_issues_error().await;
            let retry_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            let requests = mock.received_requests().await;

            assert_eq!(
                (
                    retry_result.unwrap_err().to_string(),
                    attempt::attempt_path(&issue_md_path).exists(),
                    requests
                        .iter()
                        .filter(|request| request.url.path() == "/repos/owner/repo/issues")
                        .count(),
                ),
                ("GraphQL error: query failed".to_string(), true, 1)
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_retry_posts_when_candidates_do_not_match() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, REVIEWED_DRAFT);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let args = make_args(None, false);
            let first_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Edited Draft
                    submit: true
                    ---

                    Edited body.
                "},
            );
            approve_file(&issue_md_path);

            let recent = chrono::Utc::now().to_rfc3339();
            let candidates = [
                RemoteCreatedIssue {
                    number: 41,
                    title: "Review Screen Issue",
                    body: "Body.\n",
                    created_at: &recent,
                    viewer_did_author: false,
                },
                RemoteCreatedIssue {
                    number: 40,
                    title: "Review Screen Issue",
                    body: "Body.\n",
                    created_at: "2020-01-01T00:00:00Z",
                    viewer_did_author: true,
                },
                RemoteCreatedIssue {
                    number: 39,
                    title: "Other title",
                    body: "Body.\n",
                    created_at: &recent,
                    viewer_did_author: true,
                },
                RemoteCreatedIssue {
                    number: 38,
                    title: "Review Screen Issue",
                    body: "Other body",
                    created_at: &recent,
                    viewer_did_author: true,
                },
            ];
            mock.graphql_recent_created_issues(&candidates).await;
            let retry_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            let attempt: serde_json::Value = serde_json::from_slice(
                &std::fs::read(attempt::attempt_path(&issue_md_path)).unwrap(),
            )
            .unwrap();
            let requests = mock.received_requests().await;

            assert_eq!(
                (
                    first_result.is_err(),
                    retry_result.unwrap_err().to_string(),
                    (attempt["fields"]["title"].clone(), attempt["body"].clone()),
                    requests
                        .iter()
                        .filter(|request| request.url.path() == "/repos/owner/repo/issues")
                        .count(),
                ),
                (
                    true,
                    "GitHub API error: response was lost (HTTP 502)".to_string(),
                    (
                        serde_json::json!("Edited Draft"),
                        serde_json::json!("Edited body."),
                    ),
                    2,
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_retry_applies_parent_and_sub_issue_links() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Review Screen Issue
                    parentIssue: owner/repo#1
                    subIssues:
                      - owner/repo#10
                    submit: true
                    ---

                    Body.
                "},
            );
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let args = make_args(None, false);
            let first_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            let created_at = chrono::Utc::now().to_rfc3339();
            let recent_issue = matching_recent_issue(&created_at);
            mock.graphql_recent_created_issues(&recent_issue).await;
            mock.repo("owner", "repo").get_issue_id(42, 99999).await;
            mock.repo("owner", "repo").get_issue_id(10, 11111).await;
            mock.repo("owner", "repo").add_sub_issue(1).await;
            mock.repo("owner", "repo").add_sub_issue(42).await;
            mock.repo("owner", "repo").sub_issues_empty(42).await;
            let retry_result = run_create_with_client(&args, new_dir, &client).await;
            let requests = mock.received_requests().await;

            assert_eq!(
                (
                    first_result.is_err(),
                    retry_result.is_ok(),
                    requests
                        .iter()
                        .filter(|request| {
                            request.method.as_str() == "POST"
                                && request.url.path().ends_with("/issues/1/sub_issues")
                        })
                        .count(),
                    requests
                        .iter()
                        .filter(|request| {
                            request.method.as_str() == "POST"
                                && request.url.path().ends_with("/issues/42/sub_issues")
                        })
                        .count(),
                ),
                (true, true, 1, 1)
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_retry_with_changed_draft_clears_attempt() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, REVIEWED_DRAFT);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let args = make_args(None, false);
            let _ = run_create_with_client(&args, new_dir.clone(), &client).await;
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Edited Draft
                    submit: true
                    ---

                    Edited body.
                "},
            );
            approve_file(&issue_md_path);
            let created_at = chrono::Utc::now().to_rfc3339();
            let recent_issue = matching_recent_issue(&created_at);
            mock.graphql_recent_created_issues(&recent_issue).await;
            let retry_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            let attempt_exists_after_conflict = attempt::attempt_path(&issue_md_path).exists();
            let next_result = run_create_with_client(&args, new_dir, &client).await;
            let requests = mock.received_requests().await;

            assert_eq!(
                (
                    retry_result.unwrap_err().to_string(),
                    attempt_exists_after_conflict,
                    next_result.is_err(),
                    requests.iter().filter(|request| request.url.path() == "/repos/owner/repo/issues").count(),
                ),
                (
                    "Found matching issue #42 (https://github.com/owner/repo/issues/42), but the draft title, body, labels, or assignees have changed. Use 'a gh issue-agent pull 42 -R owner/repo' to continue editing it, or run this command again to create a separate issue.".to_string(),
                    false,
                    true,
                    2,
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_retry_stops_when_labels_changed() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, REVIEWED_DRAFT);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_lost_create_response().await;
            let client = mock.client();
            let args = make_args(None, false);
            let first_result = run_create_with_client(&args, new_dir.clone(), &client).await;
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Review Screen Issue
                    labels: [urgent]
                    submit: true
                    ---

                    Body.
                "},
            );
            approve_file(&issue_md_path);
            let created_at = chrono::Utc::now().to_rfc3339();
            let recent_issue = matching_recent_issue(&created_at);
            mock.graphql_recent_created_issues(&recent_issue).await;
            let retry_result = run_create_with_client(&args, new_dir, &client).await;
            let requests = mock.received_requests().await;

            assert_eq!(
                (
                    first_result.is_err(),
                    retry_result.unwrap_err().to_string(),
                    attempt::attempt_path(&issue_md_path).exists(),
                    requests
                        .iter()
                        .filter(|request| request.url.path() == "/repos/owner/repo/issues")
                        .count(),
                    requests
                        .iter()
                        .filter(|request| request.url.path().contains("/labels"))
                        .count(),
                ),
                (
                    true,
                    "Found matching issue #42 (https://github.com/owner/repo/issues/42), but the draft title, body, labels, or assignees have changed. Use 'a gh issue-agent pull 42 -R owner/repo' to continue editing it, or run this command again to create a separate issue.".to_string(),
                    false,
                    1,
                    0,
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_dry_run() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Dry Run Test
                    submit: true
                    ---

                    Body content.
                "},
            );

            let mock = GitHubMockServer::start().await;
            // No mock setup needed - API should not be called in dry run

            let client = mock.client();
            let args = make_args(None, true);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            assert!(result.is_ok());

            // Verify directory was NOT renamed
            assert!(new_dir.exists());
        }

        #[rstest]
        #[case::not_approved(false)]
        #[case::modified_after_approval(true)]
        #[tokio::test]
        async fn test_create_issue_requires_approval(#[case] modified_after_approval: bool) {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Approval Required
                    submit: true
                    ---

                    Body.
                "},
            );

            let issue_md_path = new_dir.join("issue.md");
            if modified_after_approval {
                crate::commands::gh::issue_agent::commands::test_helpers::approve_file(
                    &issue_md_path,
                );
                write_issue_md(
                    &new_dir,
                    indoc! {"
                        ---
                        title: Changed After Approval
                        submit: true
                        ---

                        Body.
                    "},
                );
            }

            let mock = GitHubMockServer::start().await;
            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            assert_eq!(
                result.unwrap_err().to_string(),
                format!(
                    "The following files have not been approved. Run 'a gh issue-agent review <file>' for each:\n  {}",
                    issue_md_path.display()
                )
            );
            assert!(new_dir.exists());
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_consumes_approval_after_remote_create() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Existing Directory Conflict
                    submit: true
                    ---

                    Body.
                "},
            );
            let issue_md_path = new_dir.join("issue.md");
            crate::commands::gh::issue_agent::commands::test_helpers::approve_file(&issue_md_path);

            let issue_dir = new_dir.parent().unwrap().join("42");
            std::fs::create_dir_all(&issue_dir).unwrap();

            let mock = GitHubMockServer::start().await;
            mock.repo("owner", "repo")
                .issue(42)
                .title("Existing Directory Conflict")
                .body("Body.\n")
                .labels(vec![])
                .create()
                .await;

            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;
            let retry_result = run_create_with_client(&args, new_dir, &client).await;

            assert_eq!(
                (
                    result.unwrap_err().to_string(),
                    retry_result.unwrap_err().to_string(),
                    ApprovalManager::new(&issue_md_path).exists(),
                ),
                (
                    format!(
                        "Issue #42 created on GitHub, but directory '{}' already exists locally \
                         (remove or rename it). \
                         Run 'a gh issue-agent pull 42 -R owner/repo' to fetch it.",
                        issue_dir.display()
                    ),
                    format!(
                        "The following files have not been approved. Run 'a gh issue-agent review <file>' for each:\n  {}",
                        issue_md_path.display()
                    ),
                    false,
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_review_document_issue_leaves_only_review_sidecars_behind() {
            let temp = TempDir::new().unwrap();
            let repo_dir = temp.path().join("owner").join("repo");
            // The repository comes from the caller, so the directory need not be `new`.
            let draft_dir = repo_dir.join("example-draft");
            std::fs::create_dir_all(&draft_dir).unwrap();
            write_issue_md(&draft_dir, REVIEWED_DRAFT);
            for name in [
                "issue.md.done",
                "issue.md.lock",
                "issue.md.watch-web-action-snapshot",
                "notes.md",
            ] {
                std::fs::write(draft_dir.join(name), "").unwrap();
            }
            let issue_md_path = draft_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = mock_create(42, "Body.").await;
            let client = mock.client();
            let message = create_review_document_issue(&client, &issue_md_path, "owner/repo")
                .await
                .unwrap();

            assert_eq!(
                (
                    message,
                    file_names(&draft_dir),
                    file_names(&repo_dir.join("42")),
                ),
                (
                    ReviewDocumentActionOutcome {
                        message: "https://github.com/owner/repo/issues/42".to_string(),
                        url: "https://github.com/owner/repo/issues/42".to_string(),
                    },
                    vec![
                        "issue.md.done".to_string(),
                        "issue.md.lock".to_string(),
                        "issue.md.watch-web-action-snapshot".to_string(),
                    ],
                    vec![
                        ".issue.base.md".to_string(),
                        "issue.md".to_string(),
                        "notes.md".to_string(),
                    ],
                )
            );
        }

        #[rstest]
        #[case::issue_directory_exists(
            "submit: true",
            true,
            "directory '<issue_dir>' already exists locally (remove or rename it)",
            "pull"
        )]
        #[case::linking_fails(
            "subIssues: [not-a-reference]",
            false,
            "failed to apply the remaining fields: Invalid sub-issue reference: \
             'not-a-reference'. Expected format: owner/repo#number",
            "pull --force"
        )]
        #[tokio::test]
        async fn test_create_review_document_issue_succeeds_when_a_later_step_fails(
            #[case] extra_frontmatter: &str,
            #[case] issue_dir_exists: bool,
            #[case] failure: &str,
            #[case] pull: &str,
        ) {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                &formatdoc! {"
                    ---
                    title: Review Screen Issue
                    {extra_frontmatter}
                    ---

                    Body.
                "},
            );
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);
            let issue_dir = new_dir.parent().unwrap().join("42");
            if issue_dir_exists {
                std::fs::create_dir_all(&issue_dir).unwrap();
            }

            let mock = mock_create(42, "Body.").await;
            let client = mock.client();
            let message = create_review_document_issue(&client, &issue_md_path, "owner/repo")
                .await
                .map_err(|error| error.to_string());

            let failure = failure.replace("<issue_dir>", &issue_dir.display().to_string());
            assert_eq!(
                message,
                Ok(ReviewDocumentActionOutcome {
                    message: formatdoc! {"
                        https://github.com/owner/repo/issues/42
                        Issue #42 created on GitHub, but {failure}. Run 'a gh issue-agent {pull} 42 -R owner/repo' to fetch it."},
                    url: "https://github.com/owner/repo/issues/42".to_string(),
                })
            );
        }

        #[rstest]
        #[case::empty_title(
            indoc! {"
                ---
                title: ''
                submit: true
                ---
            "},
            "Failed to parse issue.md: Title cannot be empty",
            &["issue.md"]
        )]
        // No create endpoint is mounted, so GitHub answers with an error.
        #[case::rejected_by_github(
            REVIEWED_DRAFT,
            "GitHub API error: Unknown error (HTTP 404)",
            &["issue.md", "issue.md.create-attempt"]
        )]
        #[tokio::test]
        async fn test_create_review_document_issue_fails_when_nothing_was_created(
            #[case] draft: &str,
            #[case] expected_error: &str,
            #[case] expected_files: &[&str],
        ) {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, draft);
            let issue_md_path = new_dir.join("issue.md");
            approve_file(&issue_md_path);

            let mock = GitHubMockServer::start().await;
            let client = mock.client();
            let result = create_review_document_issue(&client, &issue_md_path, "owner/repo")
                .await
                .map_err(|error| error.to_string());

            assert_eq!(
                (
                    result,
                    file_names(&new_dir),
                    ApprovalManager::new(&issue_md_path).exists(),
                ),
                (
                    Err(expected_error.to_string()),
                    expected_files
                        .iter()
                        .map(|file| (*file).to_string())
                        .collect(),
                    true
                )
            );
        }

        #[rstest]
        #[case::draft_moved_away(None, &[])]
        #[case::draft_left_in_place(Some(REVIEWED_DRAFT), &[])]
        #[case::draft_rewritten(
            Some(indoc! {"
                ---
                title: Review Screen Issue
                submit: true
                ---

                Another body.
            "}),
            &["POST /repos/owner/repo/issues"]
        )]
        #[tokio::test]
        async fn test_create_issue_after_watch_web_creation(
            #[case] draft: Option<&str>,
            #[case] expected_requests: &[&str],
        ) {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            let issue_md_path = new_dir.join("issue.md");
            save_action_result(
                &issue_md_path,
                &ReviewDocumentActionResult::new(
                    ReviewDocumentAction::CreateIssue,
                    true,
                    "https://github.com/owner/repo/issues/42".to_string(),
                    document_hash_for_content(REVIEWED_DRAFT.as_bytes()),
                    None,
                ),
            )
            .unwrap();
            if let Some(draft) = draft {
                write_issue_md(&new_dir, draft);
                approve_file(&issue_md_path);
            }

            let mock = mock_create(43, "Another body.").await;
            let client = mock.client();
            let result = run_create_with_client(&make_args(None, false), new_dir, &client)
                .await
                .map_err(|error| error.to_string());
            let requests: Vec<String> = mock
                .received_requests()
                .await
                .iter()
                .map(|request| format!("{} {}", request.method.as_str(), request.url.path()))
                .collect();

            assert_eq!(
                (result, requests),
                (
                    Ok(()),
                    expected_requests
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                )
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_missing_issue_md() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            // Don't create issue.md

            let mock = GitHubMockServer::start().await;
            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir, &client).await;

            let err = result.unwrap_err();
            let err_msg = err.to_string();
            assert!(
                err_msg.starts_with("issue.md not found in "),
                "expected error to start with 'issue.md not found in ', got: {}",
                err_msg
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_invalid_format() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(&new_dir, "No title here, just body text.");

            let mock = GitHubMockServer::start().await;
            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir, &client).await;

            let err = result.unwrap_err();
            let err_msg = err.to_string();
            assert!(
                err_msg.starts_with("Failed to parse issue.md: "),
                "expected error to start with 'Failed to parse issue.md: ', got: {}",
                err_msg
            );
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_with_repo_arg() {
            let temp = TempDir::new().unwrap();
            // Create dir without owner/repo structure
            let new_dir = temp.path().join("new");
            std::fs::create_dir_all(&new_dir).unwrap();
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: With Repo Arg
                    ---

                    Body.
                "},
            );
            crate::commands::gh::issue_agent::commands::test_helpers::approve_file(
                &new_dir.join("issue.md"),
            );

            let mock = GitHubMockServer::start().await;
            mock.repo("custom", "repo")
                .issue(99)
                .title("With Repo Arg")
                .body("Body.\n")
                .labels(vec![])
                .create()
                .await;

            let client = mock.client();
            let args = make_args(Some("custom/repo".to_string()), false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            assert!(result.is_ok());

            // Verify directory was renamed
            let renamed_dir = temp.path().join("99");
            assert!(renamed_dir.exists());
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_with_sub_issues_links_via_api() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Parent Issue
                    subIssues:
                      - owner/repo#10
                    ---

                    Body.
                "},
            );
            crate::commands::gh::issue_agent::commands::test_helpers::approve_file(
                &new_dir.join("issue.md"),
            );

            let mock = GitHubMockServer::start().await;
            // Mock create-issue (POST /repos/{owner}/{repo}/issues).
            mock.repo("owner", "repo")
                .issue(50)
                .title("Parent Issue")
                .body("Body.\n")
                .labels(vec![])
                .create()
                .await;
            // Mock get_issue_id for the child reference (issue #10) so the
            // create path can resolve it to an internal ID before linking.
            mock.repo("owner", "repo").get_issue_id(10, 12345).await;
            // Mock POST .../{50}/sub_issues for adding the sub-issue link.
            mock.repo("owner", "repo").add_sub_issue(50).await;
            // Re-fetch to refresh local frontmatter post-link.
            mock.repo("owner", "repo")
                .issue(50)
                .title("Parent Issue")
                .body("Body.")
                .get()
                .await;
            mock.repo("owner", "repo").sub_issues_empty(50).await;

            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            assert!(result.is_ok(), "expected ok, got: {:?}", result.err());
            // Verify the directory was renamed to the assigned issue number.
            let renamed_dir = temp.path().join("owner").join("repo").join("50");
            assert!(renamed_dir.exists());
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_with_parent_issue_links_via_api() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Child Issue
                    parentIssue: owner/repo#1
                    ---

                    Body.
                "},
            );
            crate::commands::gh::issue_agent::commands::test_helpers::approve_file(
                &new_dir.join("issue.md"),
            );

            let mock = GitHubMockServer::start().await;
            mock.repo("owner", "repo")
                .issue(60)
                .title("Child Issue")
                .body("Body.\n")
                .labels(vec![])
                .create()
                .await;
            // get_issue_id for "this" issue (60), then add_sub_issue on parent (#1).
            mock.repo("owner", "repo").get_issue_id(60, 99999).await;
            mock.repo("owner", "repo").add_sub_issue(1).await;
            // Re-fetch after linking.
            mock.repo("owner", "repo")
                .issue(60)
                .title("Child Issue")
                .body("Body.")
                .get()
                .await;
            mock.repo("owner", "repo").sub_issues_empty(60).await;

            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            assert!(result.is_ok(), "expected ok, got: {:?}", result.err());
            let renamed_dir = temp.path().join("owner").join("repo").join("60");
            assert!(renamed_dir.exists());
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_unknown_frontmatter_key_errors() {
            let temp = TempDir::new().unwrap();
            let new_dir = setup_new_issue_dir(temp.path());
            // Typo: "parentIssues" (plural) instead of "parentIssue"
            write_issue_md(
                &new_dir,
                indoc! {"
                    ---
                    title: Typo
                    parentIssues: owner/repo#1
                    ---

                    Body.
                "},
            );

            let mock = GitHubMockServer::start().await;
            // No mocks needed; parsing should fail before any API call.
            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, new_dir.clone(), &client).await;

            let err = result.unwrap_err().to_string();
            assert_eq!(
                err,
                "Failed to parse issue.md: Unknown frontmatter key(s): parentIssues. \
                 Allowed keys: title, labels, assignees, parentIssue, subIssues, submit"
            );
            // Directory must remain unchanged on parse failure.
            assert!(new_dir.exists());
        }

        #[rstest]
        #[tokio::test]
        async fn test_create_issue_cannot_determine_repo() {
            let temp = TempDir::new().unwrap();
            // Create dir without owner/repo/new structure and no -R arg
            let some_dir = temp.path().join("random");
            std::fs::create_dir_all(&some_dir).unwrap();
            write_issue_md(
                &some_dir,
                indoc! {"
                    ---
                    title: Test
                    ---

                    Body.
                "},
            );

            let mock = GitHubMockServer::start().await;
            let client = mock.client();
            let args = make_args(None, false);
            let result = run_create_with_client(&args, some_dir, &client).await;

            let err = result.unwrap_err();
            let err_msg = err.to_string();
            assert!(
                err_msg.starts_with("Cannot determine repository from path '"),
                "expected error to start with 'Cannot determine repository from path ', got: {}",
                err_msg
            );
        }
    }

    mod get_repo_from_path_tests {
        use super::*;

        #[rstest]
        #[case::repo_argument(
            PathBuf::from("/some/random/path"),
            Some("example-org/example-repo"),
            "example-org/example-repo"
        )]
        #[case::legacy_absolute_new(
            PathBuf::from("/outside/example-org/example-repo/new"),
            None,
            "example-org/example-repo"
        )]
        #[case::relative_new(
            PathBuf::from("example-org/example-repo/new"),
            None,
            "example-org/example-repo"
        )]
        fn test_extracts_repo_from_argument_or_new_path(
            #[case] path: PathBuf,
            #[case] repo_arg: Option<&str>,
            #[case] expected: &str,
        ) {
            let repo_arg = repo_arg.map(str::to_owned);
            assert_eq!(
                get_repo_from_path_or_arg(&path, &repo_arg).unwrap(),
                expected
            );
        }

        #[rstest]
        #[case::cache_new("new", Some("example-org/example-repo"))]
        #[case::cache_slug("draft-slug", Some("example-org/example-repo"))]
        #[case::cache_new_slug("new-123", Some("example-org/example-repo"))]
        #[case::cache_numeric("123", None)]
        fn test_extracts_repo_from_cache_directory(
            #[case] directory: &str,
            #[case] expected: Option<&str>,
        ) {
            let temp = TempDir::new().unwrap();
            let cache_root = temp.path().join("gh-issue-agent");
            let draft_dir = cache_root
                .join("example-org")
                .join("example-repo")
                .join(directory);
            std::fs::create_dir_all(&draft_dir).unwrap();

            let result = get_repo_from_path_or_arg_with_cache_root(&draft_dir, &cache_root);
            match expected {
                Some(expected) => assert_eq!(result.unwrap(), expected),
                None => assert_eq!(
                    result.unwrap_err().to_string(),
                    format!(
                        "Cannot determine repository from path '{}'. Use -R owner/repo to specify.",
                        draft_dir.display()
                    ),
                ),
            }
        }

        #[rstest]
        #[case::outside_new("new", Some("example-org/example-repo"))]
        #[case::outside_slug("draft-slug", None)]
        #[case::too_short("", None)]
        fn test_uses_new_suffix_only_outside_cache(
            #[case] directory: &str,
            #[case] expected: Option<&str>,
        ) {
            let temp = TempDir::new().unwrap();
            let cache_root = temp.path().join("cache");
            std::fs::create_dir_all(&cache_root).unwrap();
            let path = if directory.is_empty() {
                PathBuf::from("new")
            } else {
                temp.path()
                    .join("outside")
                    .join("example-org")
                    .join("example-repo")
                    .join(directory)
            };
            if !directory.is_empty() {
                std::fs::create_dir_all(&path).unwrap();
            }

            let result = get_repo_from_path_or_arg_with_cache_root(&path, &cache_root);
            match expected {
                Some(expected) => assert_eq!(result.unwrap(), expected),
                None => assert_eq!(
                    result.unwrap_err().to_string(),
                    format!(
                        "Cannot determine repository from path '{}'. Use -R owner/repo to specify.",
                        path.display()
                    ),
                ),
            }
        }

        #[rstest]
        #[case::relative("relative")]
        #[case::dot("dot")]
        #[case::symlink("symlink")]
        fn test_canonicalizes_cache_paths(#[case] path_kind: &str) {
            let temp = TempDir::new().unwrap();
            let cache_root = temp.path().join("gh-issue-agent");
            let target = cache_root
                .join("example-org")
                .join("example-repo")
                .join("draft-slug");
            std::fs::create_dir_all(&target).unwrap();

            let path = match path_kind {
                "relative" => {
                    let cwd = std::env::current_dir().unwrap();
                    let cwd_components = cwd.components().collect::<Vec<_>>();
                    let root_components = cache_root.components().collect::<Vec<_>>();
                    let common_length = cwd_components
                        .iter()
                        .zip(&root_components)
                        .take_while(|(left, right)| left == right)
                        .count();
                    let mut relative_root = PathBuf::new();
                    for _ in common_length..cwd_components.len() {
                        relative_root.push("..");
                    }
                    for component in &root_components[common_length..] {
                        relative_root.push(component.as_os_str());
                    }
                    relative_root.join("example-org/example-repo/draft-slug")
                }
                "dot" => target.join("."),
                "symlink" => {
                    let link = temp.path().join("draft-link");
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(&target, &link).unwrap();
                    #[cfg(windows)]
                    std::os::windows::fs::symlink_dir(&target, &link).unwrap();
                    link
                }
                _ => unreachable!(),
            };

            assert_eq!(
                get_repo_from_path_or_arg_with_cache_root(&path, &cache_root).unwrap(),
                "example-org/example-repo",
            );
        }
    }

    struct CachePathCleanup(PathBuf);

    impl Drop for CachePathCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    mod display_new_issue_tests {
        use super::*;
        use crate::commands::gh::issue_agent::models::{EditableIssueFields, NewIssueFrontmatter};

        fn make_issue(fields: EditableIssueFields, body: &str) -> NewIssue {
            NewIssue {
                frontmatter: NewIssueFrontmatter {
                    fields,
                    ..Default::default()
                },
                body: body.to_string(),
            }
        }

        #[rstest]
        fn test_display_with_labels_and_assignees() {
            let issue = make_issue(
                EditableIssueFields {
                    title: "Test Title".to_string(),
                    labels: vec!["bug".to_string(), "urgent".to_string()],
                    assignees: vec!["user1".to_string()],
                    ..Default::default()
                },
                "Test body content.",
            );

            // Just verify it doesn't panic
            display_new_issue(&issue);
        }

        #[rstest]
        fn test_display_with_empty_body() {
            let issue = make_issue(
                EditableIssueFields {
                    title: "Title Only".to_string(),
                    ..Default::default()
                },
                "",
            );

            // Just verify it doesn't panic
            display_new_issue(&issue);
        }

        #[rstest]
        fn test_display_minimal() {
            let issue = make_issue(
                EditableIssueFields {
                    title: "Minimal".to_string(),
                    ..Default::default()
                },
                "Body",
            );

            // Just verify it doesn't panic
            display_new_issue(&issue);
        }

        #[rstest]
        fn test_display_with_parent_and_sub_issues() {
            let issue = make_issue(
                EditableIssueFields {
                    title: "Linked Issue".to_string(),
                    parent_issue: Some("owner/repo#1".to_string()),
                    sub_issues: vec!["owner/repo#10".to_string(), "owner/repo#20".to_string()],
                    ..Default::default()
                },
                "Body",
            );

            // Just verify it doesn't panic
            display_new_issue(&issue);
        }
    }
}
