use super::{ActionRecord, ReviewDocumentAction, ReviewDocumentActionOutcome};

pub(in super::super) async fn run_action(
    session_id: &str,
    record: &ActionRecord,
) -> anyhow::Result<ReviewDocumentActionOutcome> {
    match record.action {
        ReviewDocumentAction::CreatePr => {
            let target_repo_id = record
                .summary
                .target
                .repository
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
            let url = crate::commands::ai::pr_draft::submit_draft_for_review(
                record.path.clone(),
                &record.session_cwd,
                session_id,
                target_repo_id,
                record.expected_pr_target,
            )
            .await?;
            Ok(ReviewDocumentActionOutcome {
                message: url.clone(),
                url,
            })
        }
        ReviewDocumentAction::PostComment => {
            let (issue_number, repo) = issue_target(record)?;
            let url = crate::commands::gh::issue_agent::commands::push::push_review_document(
                issue_number,
                repo,
                crate::commands::gh::issue_agent::commands::push::ReviewDocumentPushScope::Comment {
                    path: record.path.clone(),
                },
            )
            .await?;
            Ok(ReviewDocumentActionOutcome {
                message: "Issue comment posted.".to_owned(),
                url,
            })
        }
        ReviewDocumentAction::UpdateIssue => {
            let (issue_number, repo) = issue_target(record)?;
            let url = crate::commands::gh::issue_agent::commands::push::push_review_document(
                issue_number,
                repo,
                crate::commands::gh::issue_agent::commands::push::ReviewDocumentPushScope::IssueBody {
                    path: record.path.clone(),
                },
            )
            .await?;
            Ok(ReviewDocumentActionOutcome {
                message: "Issue body updated.".to_owned(),
                url,
            })
        }
        ReviewDocumentAction::CreateIssue => {
            let repo = record
                .summary
                .target
                .repository
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
            crate::commands::gh::issue_agent::commands::push::create_review_document_issue(
                crate::infra::github::GitHubClient::get()?,
                &record.path,
                repo,
            )
            .await
        }
        ReviewDocumentAction::PostReplies => {
            let pr_number = record
                .summary
                .target
                .pull_request_number
                .ok_or_else(|| anyhow::anyhow!("Pull request number is unavailable"))?;
            let repo = record
                .summary
                .target
                .repository
                .clone()
                .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
            crate::commands::gh::pr_review::push_review_replies(pr_number, repo.clone()).await?;
            Ok(replies_outcome(&repo, pr_number))
        }
    }
}

/// Points at the pull request: one action posts any number of replies, possibly none.
fn replies_outcome(repo: &str, pr_number: u64) -> ReviewDocumentActionOutcome {
    ReviewDocumentActionOutcome {
        message: "Pull request replies posted.".to_owned(),
        url: format!("https://github.com/{repo}/pull/{pr_number}"),
    }
}

fn issue_target(record: &ActionRecord) -> anyhow::Result<(u64, String)> {
    let issue_number = record
        .summary
        .target
        .issue_number
        .and_then(|number| u64::try_from(number).ok())
        .ok_or_else(|| anyhow::anyhow!("Issue number is unavailable"))?;
    let repo = record
        .summary
        .target
        .repository
        .clone()
        .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
    Ok((issue_number, repo))
}

#[cfg(test)]
mod tests {
    #[test]
    fn posted_replies_link_to_the_pull_request() {
        assert_eq!(
            super::replies_outcome("sample-owner/sample-repo", 318),
            super::ReviewDocumentActionOutcome {
                message: "Pull request replies posted.".to_owned(),
                url: "https://github.com/sample-owner/sample-repo/pull/318".to_owned(),
            },
        );
    }
}
