use std::collections::HashMap;
use std::path::Path;

use super::super::common::{self, IssueContext};
use super::changeset::ChangeSet;
use crate::commands::gh::body_compare::comment_bodies_equal;
use crate::commands::gh::issue_agent::models::Comment;
use crate::commands::gh::issue_agent::storage::LocalComment;
use crate::infra::github::GitHubClient;
use crate::infra::github::post_attempt::{self, PostAttempt};
use crate::shared::human_in_the_loop::ApprovalManager;

pub(super) fn attempt_path(ctx: &IssueContext, filename: &str) -> std::path::PathBuf {
    attempt_path_for_storage(&ctx.storage, filename)
}

pub(super) fn attempt_path_for_storage(
    storage: &crate::commands::gh::issue_agent::storage::IssueStorage,
    filename: &str,
) -> std::path::PathBuf {
    storage
        .dir()
        .join("comments")
        .join(format!("{filename}.post-attempt"))
}

fn comment_url(ctx: &IssueContext, database_id: i64) -> String {
    format!(
        "https://github.com/{}/{}/issues/{}#issuecomment-{database_id}",
        ctx.owner, ctx.repo_name, ctx.issue_number
    )
}

pub(super) fn find_posted_comment<'a>(
    body: &str,
    remote_comments: &'a [Comment],
    current_user: &str,
    attempt: &PostAttempt,
) -> Option<&'a Comment> {
    remote_comments.iter().find(|remote_comment| {
        remote_comment
            .author
            .as_ref()
            .is_some_and(|author| author.login == current_user)
            && comment_bodies_equal(body, &attempt.body)
            && comment_bodies_equal(&attempt.body, &remote_comment.body)
            && crate::infra::github::created_at_is_at_or_after_attempt(
                &remote_comment.created_at,
                &attempt.started_at,
            )
    })
}

pub(super) fn was_posted_since_attempt(
    body: &str,
    remote_comments: &[Comment],
    current_user: &str,
    attempt: Option<&PostAttempt>,
) -> bool {
    attempt.is_some_and(|attempt| {
        comment_bodies_equal(body, &attempt.body)
            && find_posted_comment(&attempt.body, remote_comments, current_user, attempt).is_some()
    })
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
        let posted =
            find_posted_comment(&attempt.body, remote_comments, &ctx.current_user, &attempt);
        if !comment_bodies_equal(&attempt.body, &comment.body) {
            if let Some(posted) = posted {
                if !dry_run {
                    post_attempt::remove(&path)?;
                }
                let url = comment_url(ctx, posted.database_id);
                anyhow::bail!(
                    "The previous comment was already posted ({url}), but its draft has changed. Run 'a gh issue-agent pull {} -R {}/{}', move the desired edits into the fetched numbered comment file, and delete the new_*.md draft to continue editing it. Run this command again without pulling to post a separate comment.",
                    ctx.issue_number,
                    ctx.owner,
                    ctx.repo_name
                );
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
            was_posted_since_attempt(
                &comment.body,
                remote_comments,
                current_user,
                attempts.get(&comment.filename),
            )
        })
        .map(|comment| comment.filename.clone())
        .collect()
}

pub(super) fn remove_posted_drafts(ctx: &IssueContext, filenames: &[String]) -> anyhow::Result<()> {
    for filename in filenames {
        let path = ctx.storage.dir().join("comments").join(filename);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let _ = ApprovalManager::new(&path).remove();
        post_attempt::remove(&attempt_path(ctx, filename))?;
    }
    Ok(())
}

pub(super) async fn reconcile(
    ctx: &IssueContext,
    client: &GitHubClient,
    local: &common::LocalData,
    changeset: &ChangeSet<'_>,
    attempts: &HashMap<String, PostAttempt>,
    selected_path: Option<&Path>,
) -> anyhow::Result<Option<String>> {
    let new_remote_comments = client
        .get_comments(&ctx.owner, &ctx.repo_name, ctx.issue_number)
        .await?;
    let mut advanced = super::advance_comment_snapshot(
        local.base_comments.as_deref().unwrap_or_default(),
        &local.comments,
        &new_remote_comments,
        &changeset.comments,
    );
    let mut posted_comments = Vec::new();
    for local_comment in local.comments.iter().filter(|comment| comment.is_new()) {
        if let Some(remote_comment) = attempts.get(&local_comment.filename).and_then(|attempt| {
            find_posted_comment(
                &attempt.body,
                &new_remote_comments,
                &ctx.current_user,
                attempt,
            )
        }) {
            super::set_comment_snapshot(&mut advanced, remote_comment);
            posted_comments.push((local_comment.filename.clone(), remote_comment));
        }
    }
    if selected_path.is_some() {
        for (_, remote_comment) in &posted_comments {
            let index = new_remote_comments
                .iter()
                .position(|comment| comment.id == remote_comment.id)
                .ok_or_else(|| anyhow::anyhow!("posted comment is missing from GitHub response"))?;
            let filename = format!("{:03}_comment_{}.md", index + 1, remote_comment.database_id);
            let path = ctx.storage.dir().join("comments").join(filename);
            std::fs::write(&path, LocalComment::format_from_comment(remote_comment))?;
        }
        ctx.storage.save_base_comments(&advanced)?;
    } else {
        ctx.storage.save_comments(&new_remote_comments)?;
    }
    let mut url = posted_comments
        .first()
        .map(|(_, comment)| comment_url(ctx, comment.database_id));
    remove_posted_drafts(
        ctx,
        &posted_comments
            .into_iter()
            .map(|(filename, _)| filename)
            .collect::<Vec<_>>(),
    )?;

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
        url = Some(comment_url(ctx, remote_comment.database_id));
    }

    Ok(url)
}
