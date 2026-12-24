//! Whether what a session waits on has settled.

use std::collections::HashMap;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::types::{ObservedTarget, WaitTarget};
use crate::infra::github::{GitHubClient, IssueOrPrProgress, IssueOrPrState, PrNumberQuery};
use crate::infra::tq::{TqClient, TqTaskState};

/// Where the states of waited-on targets come from.
pub(super) trait StateSource {
    /// As `GitHubClient::get_issue_or_pr_progress_batch`.
    async fn github(
        &self,
        queries: &[PrNumberQuery],
    ) -> Result<HashMap<PrNumberQuery, Option<IssueOrPrProgress>>>;

    /// A tq task, or `None` when there is no such task.
    async fn tq_task(&self, number: u64) -> Result<Option<TqTaskState>>;
}

pub(super) struct LiveSource;

impl StateSource for LiveSource {
    async fn github(
        &self,
        queries: &[PrNumberQuery],
    ) -> Result<HashMap<PrNumberQuery, Option<IssueOrPrProgress>>> {
        GitHubClient::get()?
            .get_issue_or_pr_progress_batch(queries)
            .await
    }

    async fn tq_task(&self, number: u64) -> Result<Option<TqTaskState>> {
        let client = TqClient::detect().context("`tq` is not installed")?;
        Ok(client.task_state(number).await?)
    }
}

/// How far one target is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    #[default]
    Pending,
    /// Its state could not be fetched.
    Unknown,
    Merged,
    Approved,
    ChangesRequested,
    Closed,
    Completed,
    ClosedWithoutMerging,
    NotFound,
}

impl Progress {
    fn is_settled(self) -> bool {
        matches!(
            self,
            Self::Merged | Self::Approved | Self::Closed | Self::Completed
        )
    }

    /// Whether the target will not settle unless the session does something.
    pub(super) fn needs_decision(self) -> bool {
        matches!(
            self,
            Self::ClosedWithoutMerging | Self::NotFound | Self::ChangesRequested
        )
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pending | Self::Unknown => "still pending",
            Self::Merged => "merged",
            Self::Approved => "approved",
            Self::ChangesRequested => "changes requested",
            Self::Closed => "closed",
            Self::Completed => "completed",
            Self::ClosedWithoutMerging => "closed without merging",
            Self::NotFound => "not found",
        }
    }
}

/// Whether a wait with targets this far is over: all have settled, or one
/// needs the session to decide what to do.
pub(super) fn is_over(progress: &[Progress]) -> bool {
    progress.iter().any(|one| one.needs_decision()) || progress.iter().all(|one| one.is_settled())
}

/// The states fetched for some targets. A target whose lookup failed has no
/// entry.
#[derive(Default)]
pub(super) struct Lookup {
    pub(super) github: HashMap<PrNumberQuery, Option<IssueOrPrProgress>>,
    pub(super) tasks: HashMap<u64, Option<TqTaskState>>,
}

impl Lookup {
    pub(super) async fn fetch(
        source: &impl StateSource,
        queries: &[PrNumberQuery],
        tasks: &[u64],
    ) -> Self {
        let mut lookup = Self::default();
        if !queries.is_empty() {
            match source.github(queries).await {
                Ok(found) => lookup.github = found,
                Err(error) => tracing::warn!(
                    event = "agent.wait.github_lookup_failed",
                    error = %format!("{error:#}"),
                ),
            }
        }
        for &number in tasks {
            match source.tq_task(number).await {
                Ok(task) => {
                    lookup.tasks.insert(number, task);
                }
                Err(error) => tracing::warn!(
                    event = "agent.wait.tq_lookup_failed",
                    task = number,
                    error = %format!("{error:#}"),
                ),
            }
        }
        lookup
    }

    /// Changes requested count on an approval target, and on a merge target
    /// listed in `created_pr_urls`, the pull requests the waiting session
    /// created or updated. They count only when requested after `registered_at`:
    /// the review stands until its author reviews again, even once it has been
    /// addressed.
    pub(super) fn progress(
        &self,
        target: &WaitTarget,
        registered_at: Option<DateTime<Utc>>,
        created_pr_urls: &[String],
    ) -> Progress {
        if let WaitTarget::TqTask { number } = target {
            return match self.tasks.get(number) {
                None => Progress::Unknown,
                Some(None) => Progress::NotFound,
                Some(Some(task)) if task.status == "completed" => Progress::Completed,
                Some(Some(_)) => Progress::Pending,
            };
        }
        let item = match target
            .github_query()
            .and_then(|query| self.github.get(&query))
        {
            None => return Progress::Unknown,
            Some(None) => return Progress::NotFound,
            Some(Some(item)) => item,
        };
        match (target, item.state) {
            (WaitTarget::Issue { .. }, IssueOrPrState::Closed) => Progress::Closed,
            (WaitTarget::Issue { .. }, _) => Progress::Pending,
            (_, IssueOrPrState::Merged) => Progress::Merged,
            (_, IssueOrPrState::Closed) => Progress::ClosedWithoutMerging,
            (WaitTarget::PullRequestApproval { .. }, _) if item.approved => Progress::Approved,
            _ if item
                .changes_requested_at
                .zip(registered_at)
                .is_some_and(|(requested, registered)| requested > registered)
                && ends_on_changes(target, created_pr_urls) =>
            {
                Progress::ChangesRequested
            }
            _ => Progress::Pending,
        }
    }

    /// What to keep of `target`, which is `progress` far. `last` stands for whatever the
    /// lookup says nothing about.
    pub(super) fn observe(
        &self,
        target: &WaitTarget,
        progress: Progress,
        last: &ObservedTarget,
    ) -> ObservedTarget {
        if progress == Progress::Unknown {
            return last.clone();
        }
        let found = match target {
            WaitTarget::TqTask { number } => self
                .tasks
                .get(number)
                .and_then(Option::as_ref)
                .map(|task| (task.title.clone(), Some(task.id.clone()))),
            _ => target
                .github_query()
                .and_then(|query| self.github.get(&query))
                .and_then(Option::as_ref)
                .map(|item| (item.title.clone(), None)),
        };
        let (title, task_id) = found.map_or_else(
            || (last.title.clone(), last.task_id.clone()),
            |(title, task_id)| (Some(title), task_id),
        );
        ObservedTarget {
            progress,
            title,
            task_id,
        }
    }
}

pub(super) fn ends_on_changes(target: &WaitTarget, created_pr_urls: &[String]) -> bool {
    matches!(target, WaitTarget::PullRequestApproval { .. })
        // GitHub ignores the case of owners and repositories.
        || target.pull_request_url().is_some_and(|url| {
            created_pr_urls
                .iter()
                .any(|created| created.eq_ignore_ascii_case(&url))
        })
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;
    use crate::infra::github::IssueOrPrKind;

    /// Answers from a fixed lookup. A target with no entry fails to be fetched.
    #[derive(Default)]
    pub(in super::super) struct FakeSource(pub(in super::super) Lookup);

    impl StateSource for FakeSource {
        async fn github(
            &self,
            queries: &[PrNumberQuery],
        ) -> Result<HashMap<PrNumberQuery, Option<IssueOrPrProgress>>> {
            Ok(queries
                .iter()
                .filter_map(|query| Some((query.clone(), self.0.github.get(query)?.clone())))
                .collect())
        }

        async fn tq_task(&self, number: u64) -> Result<Option<TqTaskState>> {
            self.0
                .tasks
                .get(&number)
                .cloned()
                .context("synthetic lookup failure")
        }
    }

    pub(in super::super) fn tq_task(number: u64, status: &str) -> Option<TqTaskState> {
        Some(TqTaskState {
            id: format!("sample-task-{number}"),
            title: "Sample task".to_string(),
            status: status.to_string(),
        })
    }

    /// What is kept of a `pull_request` of this module that is `progress` far.
    pub(in super::super) fn observed(progress: Progress) -> ObservedTarget {
        ObservedTarget {
            progress,
            title: Some("Sample change".to_string()),
            task_id: None,
        }
    }

    pub(in super::super) fn query(number: u64) -> PrNumberQuery {
        PrNumberQuery {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number,
        }
    }

    pub(in super::super) fn pull_request(state: IssueOrPrState) -> Option<IssueOrPrProgress> {
        Some(IssueOrPrProgress {
            kind: IssueOrPrKind::PullRequest,
            title: "Sample change".to_string(),
            state,
            approved: false,
            changes_requested_at: None,
        })
    }

    pub(in super::super) fn approved_pull_request() -> Option<IssueOrPrProgress> {
        Some(IssueOrPrProgress {
            kind: IssueOrPrKind::PullRequest,
            title: "Sample change".to_string(),
            state: IssueOrPrState::Open,
            approved: true,
            changes_requested_at: None,
        })
    }

    /// An open pull request with changes requested at `at`.
    pub(in super::super) fn changes_requested_pull_request(
        at: DateTime<Utc>,
    ) -> Option<IssueOrPrProgress> {
        pull_request(IssueOrPrState::Open).map(|item| IssueOrPrProgress {
            changes_requested_at: Some(at),
            ..item
        })
    }

    pub(in super::super) fn issue(state: IssueOrPrState) -> Option<IssueOrPrProgress> {
        Some(IssueOrPrProgress {
            kind: IssueOrPrKind::Issue,
            title: "Sample issue".to_string(),
            state,
            approved: false,
            changes_requested_at: None,
        })
    }

    /// The pull request target `example-org/sample#<number>`.
    pub(in super::super) fn merge_target(number: u64) -> WaitTarget {
        WaitTarget::PullRequest {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use rstest::rstest;

    use super::testing::{
        approved_pull_request, changes_requested_pull_request, issue, merge_target, pull_request,
        query, tq_task,
    };
    use super::*;

    fn approval_target() -> WaitTarget {
        WaitTarget::PullRequestApproval {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 1,
        }
    }

    fn issue_target() -> WaitTarget {
        WaitTarget::Issue {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 1,
        }
    }

    #[rstest]
    #[case::open(merge_target(1), pull_request(IssueOrPrState::Open), Progress::Pending)]
    #[case::merged(
        merge_target(1),
        pull_request(IssueOrPrState::Merged),
        Progress::Merged
    )]
    #[case::closed_unmerged(
        merge_target(1),
        pull_request(IssueOrPrState::Closed),
        Progress::ClosedWithoutMerging
    )]
    #[case::approval_does_not_merge(merge_target(1), approved_pull_request(), Progress::Pending)]
    #[case::approved(approval_target(), approved_pull_request(), Progress::Approved)]
    #[case::not_yet_approved(
        approval_target(),
        pull_request(IssueOrPrState::Open),
        Progress::Pending
    )]
    #[case::merged_before_approval(
        approval_target(),
        pull_request(IssueOrPrState::Merged),
        Progress::Merged
    )]
    #[case::closed_before_approval(
        approval_target(),
        pull_request(IssueOrPrState::Closed),
        Progress::ClosedWithoutMerging
    )]
    #[case::open_issue(issue_target(), issue(IssueOrPrState::Open), Progress::Pending)]
    #[case::closed_issue(issue_target(), issue(IssueOrPrState::Closed), Progress::Closed)]
    #[case::missing(merge_target(1), None, Progress::NotFound)]
    fn judges_a_github_target(
        #[case] target: WaitTarget,
        #[case] item: Option<IssueOrPrProgress>,
        #[case] expected: Progress,
    ) {
        let lookup = Lookup {
            github: HashMap::from([(query(1), item)]),
            ..Lookup::default()
        };

        assert_eq!(lookup.progress(&target, None, &[]), expected);
    }

    fn at(second: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + TimeDelta::seconds(second)
    }

    /// Changes were requested at second 10.
    #[rstest]
    #[case::after_registration(
        approval_target(),
        IssueOrPrState::Open,
        false,
        Some(9),
        &[],
        Progress::ChangesRequested
    )]
    #[case::before_registration(
        approval_target(),
        IssueOrPrState::Open,
        false,
        Some(11),
        &[],
        Progress::Pending
    )]
    #[case::unknown_registration(
        approval_target(),
        IssueOrPrState::Open,
        false,
        None,
        &[],
        Progress::Pending
    )]
    #[case::own_merge_wait(
        merge_target(1),
        IssueOrPrState::Open,
        false,
        Some(9),
        &["https://github.com/example-org/sample/pull/1"],
        Progress::ChangesRequested
    )]
    #[case::own_merge_wait_in_another_case(
        merge_target(1),
        IssueOrPrState::Open,
        false,
        Some(9),
        &["https://github.com/Example-Org/Sample/pull/1"],
        Progress::ChangesRequested
    )]
    #[case::merge_wait_on_anothers_pull_request(
        merge_target(1),
        IssueOrPrState::Open,
        false,
        Some(9),
        &["https://github.com/example-org/sample/pull/10"],
        Progress::Pending
    )]
    #[case::own_merge_wait_before_registration(
        merge_target(1),
        IssueOrPrState::Open,
        false,
        Some(11),
        &["https://github.com/example-org/sample/pull/1"],
        Progress::Pending
    )]
    #[case::own_merge_wait_without_registration(
        merge_target(1),
        IssueOrPrState::Open,
        false,
        None,
        &["https://github.com/example-org/sample/pull/1"],
        Progress::Pending
    )]
    #[case::approved_wins(
        approval_target(),
        IssueOrPrState::Open,
        true,
        Some(9),
        &[],
        Progress::Approved
    )]
    #[case::merged_wins(
        approval_target(),
        IssueOrPrState::Merged,
        false,
        Some(9),
        &[],
        Progress::Merged
    )]
    #[case::closed_wins(
        approval_target(),
        IssueOrPrState::Closed,
        false,
        Some(9),
        &[],
        Progress::ClosedWithoutMerging
    )]
    fn judges_requested_changes(
        #[case] target: WaitTarget,
        #[case] state: IssueOrPrState,
        #[case] approved: bool,
        #[case] registered_at: Option<i64>,
        #[case] created: &[&str],
        #[case] expected: Progress,
    ) {
        let item = changes_requested_pull_request(at(10)).map(|item| IssueOrPrProgress {
            state,
            approved,
            ..item
        });
        let lookup = Lookup {
            github: HashMap::from([(query(1), item)]),
            ..Lookup::default()
        };

        let created = created.iter().map(ToString::to_string).collect::<Vec<_>>();

        assert_eq!(
            lookup.progress(&target, registered_at.map(at), &created),
            expected
        );
    }

    #[rstest]
    #[case::open(Some(Some("todo")), Progress::Pending)]
    #[case::completed(Some(Some("completed")), Progress::Completed)]
    #[case::missing(Some(None), Progress::NotFound)]
    #[case::not_fetched(None, Progress::Unknown)]
    fn judges_a_tq_task(#[case] status: Option<Option<&str>>, #[case] expected: Progress) {
        let lookup = Lookup {
            tasks: status
                .map(|status| (1, status.and_then(|status| tq_task(1, status))))
                .into_iter()
                .collect(),
            ..Lookup::default()
        };

        assert_eq!(
            lookup.progress(&WaitTarget::TqTask { number: 1 }, None, &[]),
            expected
        );
    }

    #[rstest]
    #[case::all_settled(&[Progress::Merged, Progress::Completed], true)]
    #[case::one_pending(&[Progress::Merged, Progress::Pending], false)]
    #[case::one_not_fetched(&[Progress::Merged, Progress::Unknown], false)]
    #[case::one_closed_unmerged(&[Progress::Pending, Progress::ClosedWithoutMerging], true)]
    #[case::one_missing(&[Progress::Unknown, Progress::NotFound], true)]
    #[case::one_with_changes_requested(&[Progress::Pending, Progress::ChangesRequested], true)]
    fn wait_ends_when_all_settle_or_one_cannot(
        #[case] progress: &[Progress],
        #[case] expected: bool,
    ) {
        assert_eq!(is_over(progress), expected);
    }
}
