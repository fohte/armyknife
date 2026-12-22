use std::path::{Path, PathBuf};

use anyhow::Context as _;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::commands::gh::issue_agent::body_compare::bodies_equal;
use crate::commands::gh::issue_agent::models::{
    EditableIssueFields, Issue, IssueFrontmatter, NewIssue,
};
use crate::commands::gh::issue_agent::storage::IssueContent;
use crate::infra::github::GitHubClient;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct CreateAttempt {
    started_at: DateTime<Utc>,
    fields: EditableIssueFields,
    body: String,
}

impl CreateAttempt {
    fn from_new_issue(issue: &NewIssue) -> Self {
        Self {
            started_at: Utc::now(),
            fields: issue.frontmatter.fields.clone(),
            body: issue.body.clone(),
        }
    }
}

pub(super) fn attempt_path(issue_md_path: &Path) -> PathBuf {
    issue_md_path.with_file_name("issue.md.create-attempt")
}

pub(super) fn remove_attempt(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| {
            format!(
                "Failed to remove create attempt record at {}",
                path.display()
            )
        }),
    }
}

pub(super) async fn create_or_recover(
    client: &GitHubClient,
    owner: &str,
    repo_name: &str,
    issue_md_path: &Path,
    new_issue: &NewIssue,
) -> anyhow::Result<(Issue, Option<IssueContent>)> {
    let path = attempt_path(issue_md_path);
    let previous_attempt = read_attempt(&path)?;
    if let Some(attempt) = &previous_attempt {
        // GitHub timestamps have second precision, and local clocks can differ.
        let cutoff = attempt.started_at - Duration::minutes(1);
        let recent_issues = client
            .recent_issues_for_create_retry(owner, repo_name, cutoff)
            .await?;
        let matched = recent_issues.into_iter().find(|issue| {
            issue.viewer_did_author
                && issue.created_at >= cutoff
                && issue.title == attempt.fields.title
                && bodies_equal(issue.body.as_deref().unwrap_or_default(), &attempt.body)
        });

        if let Some(matched) = matched {
            if new_issue.title() != attempt.fields.title
                || !bodies_equal(&new_issue.body, &attempt.body)
                || new_issue.labels() != attempt.fields.labels
                || new_issue.assignees() != attempt.fields.assignees
            {
                remove_attempt(&path)?;
                let number = matched.number;
                anyhow::bail!(
                    "Found matching issue #{number} (https://github.com/{owner}/{repo_name}/issues/{number}), but the draft title, body, labels, or assignees have changed. Use 'a gh issue-agent pull {number} -R {owner}/{repo_name}' to continue editing it, or run this command again to create a separate issue."
                );
            }

            let issue = client
                .get_issue(
                    owner,
                    repo_name,
                    u64::try_from(matched.number).context("invalid issue number returned")?,
                )
                .await?;
            tracing::info!(
                issue_number = matched.number,
                "adopting issue found after an ambiguous create response"
            );
            let base_issue = build_attempt_base_issue(attempt, &issue);
            return Ok((issue, Some(base_issue)));
        }
    }

    let attempt = CreateAttempt::from_new_issue(new_issue);
    write_attempt(&path, &attempt)?;
    if previous_attempt.is_some() {
        tracing::info!("no matching issue found for create retry; posting a new issue");
    }
    println!();
    println!("Creating issue on GitHub...");
    let created = client
        .create_issue(
            owner,
            repo_name,
            new_issue.title(),
            &new_issue.body,
            new_issue.labels(),
            new_issue.assignees(),
        )
        .await?;
    Ok((created, None))
}

fn read_attempt(path: &Path) -> anyhow::Result<Option<CreateAttempt>> {
    match std::fs::read_to_string(path) {
        Ok(content) => serde_json::from_str(&content).map(Some).with_context(|| {
            format!(
                "Failed to parse create attempt record at {}",
                path.display()
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn write_attempt(path: &Path, attempt: &CreateAttempt) -> anyhow::Result<()> {
    let serialized = serde_json::to_vec(attempt)?;
    let temp_path = path.with_extension("create-attempt.tmp");
    std::fs::write(&temp_path, serialized).with_context(|| {
        format!(
            "Failed to write create attempt record at {}",
            path.display()
        )
    })?;
    std::fs::rename(&temp_path, path)
        .with_context(|| format!("Failed to save create attempt record at {}", path.display()))
}

fn build_attempt_base_issue(attempt: &CreateAttempt, issue: &Issue) -> IssueContent {
    let mut frontmatter = IssueFrontmatter::from_issue(issue);
    // Fields handled by post-create sync stay changed so adoption still applies them.
    frontmatter.fields = EditableIssueFields {
        title: attempt.fields.title.clone(),
        labels: attempt.fields.labels.clone(),
        assignees: attempt.fields.assignees.clone(),
        milestone: None,
        parent_issue: None,
        sub_issues: vec![],
    };
    IssueContent {
        frontmatter,
        body: attempt.body.clone(),
    }
}
