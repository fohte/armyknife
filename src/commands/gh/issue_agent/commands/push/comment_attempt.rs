use std::collections::HashMap;
use std::path::Path;

use super::super::common::{self, IssueContext};
use super::changeset::{ChangeSet, CommentChange};
use crate::commands::gh::issue_agent::body_compare::comment_bodies_equal;
use crate::commands::gh::issue_agent::models::Comment;
use crate::commands::gh::issue_agent::storage::LocalComment;
use crate::infra::github::GitHubClient;
use crate::infra::github::post_attempt::{self, PostAttempt};
use crate::shared::human_in_the_loop::ApprovalManager;

pub(super) fn attempt_path(ctx: &IssueContext, filename: &str) -> std::path::PathBuf {
    ctx.storage
        .dir()
        .join("comments")
        .join(format!("{filename}.post-attempt"))
}

pub(super) fn load_attempts(
    ctx: &IssueContext,
    comments: &[LocalComment],
    remote_comments: &[Comment],
    dry_run: bool,
) -> anyhow::Result<HashMap<String, PostAttempt>> {
    let mut attempts = HashMap::new();
    for comment in comments.iter().filter(|comment| comment.is_new()) {
        let path = attempt_path(ctx, &comment.filename);
        let Some(attempt) = post_attempt::read::<PostAttempt>(&path)? else {
            continue;
        };
        let posted = remote_comments.iter().find(|remote_comment| {
            remote_comment
                .author
                .as_ref()
                .is_some_and(|author| author.login == ctx.current_user)
                && comment_bodies_equal(&attempt.body, &remote_comment.body)
                && crate::infra::github::created_at_is_at_or_after_attempt(
                    &remote_comment.created_at,
                    &attempt.started_at,
                )
        });
        if attempt.body != comment.body {
            if let Some(posted) = posted {
                if !dry_run {
                    post_attempt::remove(&path)?;
                }
                let url = format!(
                    "https://github.com/{}/{}/issues/{}#issuecomment-{}",
                    ctx.owner, ctx.repo_name, ctx.issue_number, posted.database_id
                );
                anyhow::bail!(
                    "The previous comment was already posted ({url}), but its draft has changed. Pull the Issue with 'a gh issue-agent pull {} -R {}/{}' to continue editing it, or run this command again to post a separate comment.",
                    ctx.issue_number,
                    ctx.owner,
                    ctx.repo_name
                );
            }
            if !dry_run {
                continue;
            }
        } else {
            attempts.insert(comment.filename.clone(), attempt);
        }
    }
    Ok(attempts)
}

pub(super) fn recovered_filenames(
    local_comments: &[LocalComment],
    remote_comments: &[Comment],
    current_user: &str,
    attempts: &HashMap<String, PostAttempt>,
) -> Vec<String> {
    local_comments
        .iter()
        .filter(|comment| comment.is_new())
        .filter(|comment| {
            attempts.get(&comment.filename).is_some_and(|attempt| {
                comment_bodies_equal(&attempt.body, &comment.body)
                    && remote_comments.iter().any(|remote_comment| {
                        remote_comment
                            .author
                            .as_ref()
                            .is_some_and(|author| author.login == current_user)
                            && comment_bodies_equal(&attempt.body, &remote_comment.body)
                            && crate::infra::github::created_at_is_at_or_after_attempt(
                                &remote_comment.created_at,
                                &attempt.started_at,
                            )
                    })
            })
        })
        .map(|comment| comment.filename.clone())
        .collect()
}

pub(super) async fn reconcile(
    ctx: &IssueContext,
    client: &GitHubClient,
    local: &common::LocalData,
    changeset: &ChangeSet<'_>,
    attempts: &HashMap<String, PostAttempt>,
    selected_path: Option<&Path>,
) -> anyhow::Result<()> {
    let new_remote_comments = client
        .get_comments(&ctx.owner, &ctx.repo_name, ctx.issue_number)
        .await?;
    let mut advanced = super::advance_comment_snapshot(
        local.base_comments.as_deref().unwrap_or_default(),
        &local.comments,
        &new_remote_comments,
        &changeset.comments,
    );
    let mut posted_filenames = Vec::new();
    for local_comment in local.comments.iter().filter(|comment| comment.is_new()) {
        if let Some(remote_comment) = new_remote_comments.iter().find(|remote_comment| {
            remote_comment
                .author
                .as_ref()
                .is_some_and(|author| author.login == ctx.current_user)
                && attempts
                    .get(&local_comment.filename)
                    .is_some_and(|attempt| {
                        crate::infra::github::created_at_is_at_or_after_attempt(
                            &remote_comment.created_at,
                            &attempt.started_at,
                        ) && comment_bodies_equal(&attempt.body, &remote_comment.body)
                    })
        }) {
            super::set_comment_snapshot(&mut advanced, remote_comment);
            posted_filenames.push(local_comment.filename.clone());
        }
    }
    ctx.storage.save_base_comments(&advanced)?;
    for filename in posted_filenames {
        let path = ctx.storage.dir().join("comments").join(&filename);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let _ = ApprovalManager::new(&path).remove();
        post_attempt::remove(&attempt_path(ctx, &filename))?;
    }

    if let Some(local_comment) = local.comments.iter().find(|comment| {
        selected_path.is_some_and(|selected_path| {
            !comment.is_new()
                && super::paths_match(
                    &ctx.storage.dir().join("comments").join(&comment.filename),
                    selected_path,
                )
        })
    }) && let Some(comment_id) = local_comment.metadata.id.as_deref()
        && let Some(remote_comment) = new_remote_comments
            .iter()
            .find(|comment| comment.id == comment_id)
    {
        let content = LocalComment::format_from_comment(remote_comment);
        std::fs::write(
            ctx.storage
                .dir()
                .join("comments")
                .join(&local_comment.filename),
            content,
        )?;
    }

    Ok(())
}
