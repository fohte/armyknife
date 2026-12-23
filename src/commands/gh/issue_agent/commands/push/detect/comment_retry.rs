use crate::commands::gh::issue_agent::models::Comment;
use crate::commands::gh::issue_agent::storage::LocalComment;
use std::collections::HashMap;

use crate::infra::github::post_attempt::PostAttempt;

use super::super::changeset::CommentChange;
use super::super::comment_attempt::was_posted_since_attempt;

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
