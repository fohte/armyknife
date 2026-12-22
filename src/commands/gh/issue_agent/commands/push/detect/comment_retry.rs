use crate::commands::gh::issue_agent::body_compare::comment_bodies_equal;
use crate::commands::gh::issue_agent::models::Comment;
use crate::commands::gh::issue_agent::storage::LocalComment;
use crate::infra::github::created_at_is_at_or_after_attempt;
use std::collections::HashMap;

use crate::infra::github::post_attempt::PostAttempt;

use super::super::changeset::CommentChange;

pub(super) fn new_comment_change<'a>(
    local_comment: &'a LocalComment,
    remote_comments: &[Comment],
    current_user: &str,
    post_attempts: &HashMap<String, PostAttempt>,
) -> Option<CommentChange<'a>> {
    if was_posted_since_attempt(
        &local_comment.body,
        remote_comments,
        current_user,
        post_attempts.get(&local_comment.filename),
    ) {
        None
    } else {
        Some(CommentChange::New {
            filename: &local_comment.filename,
            body: &local_comment.body,
        })
    }
}

fn was_posted_since_attempt(
    local_body: &str,
    remote_comments: &[Comment],
    current_user: &str,
    attempt: Option<&PostAttempt>,
) -> bool {
    attempt.is_some_and(|attempt| {
        comment_bodies_equal(local_body, &attempt.body)
            && remote_comments.iter().any(|remote_comment| {
                created_at_is_at_or_after_attempt(&remote_comment.created_at, &attempt.started_at)
                    && remote_comment
                        .author
                        .as_ref()
                        .is_some_and(|author| author.login == current_user)
                    && comment_bodies_equal(&attempt.body, &remote_comment.body)
            })
    })
}
