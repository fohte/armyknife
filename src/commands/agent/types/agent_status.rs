use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::super::wait::Progress;
use crate::infra::github::PrNumberQuery;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub kind: String,
    pub note: String,
    /// The time this status was set; absent for records written before timestamps were added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_at: Option<DateTime<Utc>>,
    /// Targets whose settlement resumes the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<AgentWait>,
}

impl AgentStatus {
    /// The status without what was observed of its targets. Agents must only be given this,
    /// as anyone who can open an issue can write its title.
    pub fn without_observed(&self) -> Self {
        let mut status = self.clone();
        if let Some(wait) = status.wait.as_mut() {
            wait.observed.clear();
        }
        status
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentWait {
    pub targets: Vec<WaitTarget>,
    /// What was last learned of the target at the same index. Records can lack it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observed: Vec<ObservedTarget>,
    /// Whether the message saying that the wait settled has been saved for delivery.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notified: bool,
}

/// What a lookup last learned of one target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedTarget {
    #[serde(default)]
    pub progress: Progress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The UUID of a tq task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

/// One thing a session waits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WaitTarget {
    /// Settles when the pull request is merged.
    PullRequest {
        owner: String,
        repo: String,
        number: u64,
    },
    /// Settles when the pull request is approved, or merged before that.
    PullRequestApproval {
        owner: String,
        repo: String,
        number: u64,
    },
    /// Settles when the issue is closed.
    Issue {
        owner: String,
        repo: String,
        number: u64,
    },
    /// Settles when the tq task is completed.
    TqTask { number: u64 },
}

impl WaitTarget {
    /// The issue or pull request to look up on GitHub.
    pub fn github_query(&self) -> Option<PrNumberQuery> {
        match self {
            Self::PullRequest {
                owner,
                repo,
                number,
            }
            | Self::PullRequestApproval {
                owner,
                repo,
                number,
            }
            | Self::Issue {
                owner,
                repo,
                number,
            } => Some(PrNumberQuery {
                owner: owner.clone(),
                repo: repo.clone(),
                number: *number,
            }),
            Self::TqTask { .. } => None,
        }
    }

    pub fn pull_request_url(&self) -> Option<String> {
        match self {
            Self::PullRequest {
                owner,
                repo,
                number,
            }
            | Self::PullRequestApproval {
                owner,
                repo,
                number,
            } => Some(format!("https://github.com/{owner}/{repo}/pull/{number}")),
            Self::Issue { .. } | Self::TqTask { .. } => None,
        }
    }
}

impl fmt::Display for WaitTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PullRequest {
                owner,
                repo,
                number,
            }
            | Self::PullRequestApproval {
                owner,
                repo,
                number,
            }
            | Self::Issue {
                owner,
                repo,
                number,
            } => write!(f, "{owner}/{repo}#{number}"),
            Self::TqTask { number } => write!(f, "tq-{number}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    #[test]
    fn arbitrary_status_names_and_waits_survive_session_serialization() {
        let status = AgentStatus {
            kind: "needs_attention".to_string(),
            note: "review the proposal".to_string(),
            set_at: None,
            wait: Some(AgentWait {
                targets: vec![
                    WaitTarget::PullRequestApproval {
                        owner: "example-org".to_string(),
                        repo: "sample".to_string(),
                        number: 1,
                    },
                    WaitTarget::TqTask { number: 2 },
                ],
                observed: vec![
                    ObservedTarget {
                        progress: Progress::Approved,
                        title: Some("Sample change".to_string()),
                        task_id: None,
                    },
                    ObservedTarget {
                        progress: Progress::Pending,
                        title: Some("Sample task".to_string()),
                        task_id: Some("sample-task-id".to_string()),
                    },
                ],
                notified: true,
            }),
        };

        assert_eq!(
            serde_json::from_value::<AgentStatus>(
                serde_json::to_value(&status).expect("status should serialize")
            )
            .expect("status should deserialize"),
            status,
        );
    }

    #[test]
    fn status_without_a_wait_still_loads() {
        assert_eq!(
            serde_json::from_str::<AgentStatus>(indoc! {r#"
                {"kind": "wait", "note": "waiting for CI"}
            "#})
            .expect("status should deserialize"),
            AgentStatus {
                kind: "wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            },
        );
    }
}
