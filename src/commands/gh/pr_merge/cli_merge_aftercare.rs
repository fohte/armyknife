use std::future::Future;

use super::{MergeOutcome, PrMergeClient, PrSnapshot, linked_tasks, watch_web};
use crate::shared::env_var::EnvVars;

const POST_PR_MERGE_HOOK: &str = "post-pr-merge";

pub(super) fn pr_merge_hook_env<'a>(
    pr_number: &'a str,
    owner: &'a str,
    repo: &'a str,
    pr_url: &'a str,
    head_sha: &'a str,
) -> [(&'static str, &'a str); 5] {
    [
        (EnvVars::pr_number_name(), pr_number),
        (EnvVars::pr_owner_name(), owner),
        (EnvVars::pr_repo_name(), repo),
        (EnvVars::pr_url_name(), pr_url),
        (EnvVars::pr_head_sha_name(), head_sha),
    ]
}

pub(super) struct CliMergeContext<'a> {
    pub(super) owner: &'a str,
    pub(super) repo: &'a str,
    pub(super) pr_number: u64,
    pub(super) expected_head_sha: Option<&'a str>,
}

pub(super) async fn run_cli_merge_with_aftercare<C, CF, R, RF, H, W>(
    client: &impl PrMergeClient,
    pre_merge_hook: &mut impl FnMut(&[(&str, &str)]) -> anyhow::Result<()>,
    context: CliMergeContext<'_>,
    close_worktree: C,
    report_linked_task: R,
    post_merge_hook: &mut H,
    mut warn_hook_failure: W,
) -> anyhow::Result<MergeOutcome>
where
    C: FnOnce(PrSnapshot) -> CF,
    CF: Future<Output = anyhow::Result<()>>,
    R: FnOnce(Option<String>) -> RF,
    RF: Future<Output = ()>,
    H: FnMut(&str, &[(&str, &str)]) -> anyhow::Result<()>,
    W: FnMut(anyhow::Error),
{
    let outcome = watch_web::run_merge_and_close_with_expected_head(
        client,
        pre_merge_hook,
        context.owner,
        context.repo,
        context.pr_number,
        context.expected_head_sha,
        close_worktree,
    )
    .await?;
    report_linked_task(linked_tasks::pr_url_for_merged_outcome(&outcome).map(str::to_owned)).await;

    if let MergeOutcome::Merged(merged_pr) = &outcome {
        let pr_number = context.pr_number.to_string();
        let hook_env = pr_merge_hook_env(
            &pr_number,
            context.owner,
            context.repo,
            &merged_pr.url,
            &merged_pr.head_sha,
        );
        if let Err(error) = post_merge_hook(POST_PR_MERGE_HOOK, &hook_env) {
            warn_hook_failure(error);
        }
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    use rstest::{fixture, rstest};

    use crate::infra::github::{
        AsyncMergeResult, MergeResult, PrState, PullRequestStack, PullRequestStackEntry,
    };

    use super::*;

    #[fixture]
    fn events() -> Rc<RefCell<Vec<String>>> {
        Rc::new(RefCell::new(Vec::new()))
    }

    fn snapshot(state: PrState, head_sha: &str) -> PrSnapshot {
        PrSnapshot {
            state,
            head_sha: head_sha.to_string(),
            head_ref_name: "topic/sample-branch".to_string(),
            base_ref_name: "main".to_string(),
            head_repository: Some("sample-org/sample-repo".to_string()),
            merge_state_status: "CLEAN".to_string(),
            url: "https://github.com/sample-org/sample-repo/pull/42".to_string(),
        }
    }

    struct FakePrMergeClient {
        snapshots: RefCell<VecDeque<PrSnapshot>>,
        events: Rc<RefCell<Vec<String>>>,
        merge_result: AsyncMergeResult,
    }

    impl FakePrMergeClient {
        fn new(
            snapshots: Vec<PrSnapshot>,
            events: Rc<RefCell<Vec<String>>>,
            merge_result: AsyncMergeResult,
        ) -> Self {
            Self {
                snapshots: RefCell::new(snapshots.into()),
                events,
                merge_result,
            }
        }
    }

    impl PrMergeClient for FakePrMergeClient {
        fn view_pr(
            &self,
            _owner: &str,
            _repo: &str,
            _pr_number: u64,
        ) -> anyhow::Result<PrSnapshot> {
            self.events.borrow_mut().push("view".to_string());
            self.snapshots
                .borrow_mut()
                .pop_front()
                .ok_or_else(|| anyhow::anyhow!("No fake PR snapshot remains"))
        }

        async fn get_stack_for_pull_request(
            &self,
            _owner: &str,
            _repo: &str,
            _pr_number: u64,
        ) -> anyhow::Result<Option<PullRequestStack>> {
            self.events.borrow_mut().push("stack".to_string());
            Ok(None)
        }

        async fn get_pull_requests_in_stack(
            &self,
            _owner: &str,
            _repo: &str,
            _stack_number: u64,
        ) -> anyhow::Result<Vec<PullRequestStackEntry>> {
            Ok(Vec::new())
        }

        fn wait_for_required_checks(
            &self,
            _owner: &str,
            _repo: &str,
            _pr_number: u64,
        ) -> anyhow::Result<()> {
            self.events.borrow_mut().push("checks".to_string());
            Ok(())
        }

        async fn merge_async(
            &self,
            _owner: &str,
            _repo: &str,
            _pr_number: u64,
            head_sha: &str,
        ) -> anyhow::Result<AsyncMergeResult> {
            self.events.borrow_mut().push(format!("merge:{head_sha}"));
            Ok(self.merge_result.clone())
        }

        async fn merge_sync(
            &self,
            _owner: &str,
            _repo: &str,
            _pr_number: u64,
            head_sha: &str,
        ) -> anyhow::Result<MergeResult> {
            self.events
                .borrow_mut()
                .push(format!("merge-sync:{head_sha}"));
            Ok(MergeResult::Merged {
                sha: Some("sample-merge".to_string()),
            })
        }

        async fn branch_requires_merge_queue(
            &self,
            _owner: &str,
            _repo: &str,
            branch: &str,
        ) -> anyhow::Result<bool> {
            self.events
                .borrow_mut()
                .push(format!("merge-queue:{branch}"));
            Ok(false)
        }
    }

    #[rstest]
    #[case::successful_hook(false, vec!["post-pr-merge"])]
    #[case::failed_hook(true, vec!["post-pr-merge", "warning: fake post hook failed"])]
    #[tokio::test]
    async fn cli_merge_runs_post_hook_after_worktree_close_and_linked_task_report(
        #[case] hook_fails: bool,
        #[case] expected_aftercare: Vec<&str>,
        events: Rc<RefCell<Vec<String>>>,
    ) {
        let client = FakePrMergeClient::new(
            vec![
                snapshot(PrState::Open, "head-a"),
                snapshot(PrState::Open, "head-a"),
                snapshot(PrState::Merged, "head-a"),
            ],
            Rc::clone(&events),
            AsyncMergeResult::Merged {
                sha: Some("sample-merge".to_string()),
            },
        );
        let mut pre_merge_hook = |_: &[(&str, &str)]| {
            events.borrow_mut().push("pre-pr-merge".to_string());
            Ok(())
        };
        let post_hook_env = Rc::new(RefCell::new(Vec::new()));
        let env_capture = Rc::clone(&post_hook_env);
        let hook_events = Rc::clone(&events);
        let mut post_merge_hook = move |hook_name: &str, env: &[(&str, &str)]| {
            *env_capture.borrow_mut() = env
                .iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                .collect();
            hook_events.borrow_mut().push(hook_name.to_string());
            if hook_fails {
                anyhow::bail!("fake post hook failed");
            }
            Ok(())
        };
        let warning_events = Rc::clone(&events);
        let result = run_cli_merge_with_aftercare(
            &client,
            &mut pre_merge_hook,
            CliMergeContext {
                owner: "sample-org",
                repo: "sample-repo",
                pr_number: 42,
                expected_head_sha: None,
            },
            |merged_pr| {
                let close_events = Rc::clone(&events);
                async move {
                    close_events
                        .borrow_mut()
                        .push(format!("worktree-close:{}", merged_pr.head_ref_name));
                    Ok(())
                }
            },
            |pr_url| {
                let task_events = Rc::clone(&events);
                async move {
                    if pr_url.is_some() {
                        task_events.borrow_mut().push("tq-report".to_string());
                    }
                }
            },
            &mut post_merge_hook,
            |error| {
                warning_events
                    .borrow_mut()
                    .push(format!("warning: {error}"));
            },
        )
        .await;
        let mut expected_events = vec![
            "view".to_string(),
            "stack".to_string(),
            "pre-pr-merge".to_string(),
            "checks".to_string(),
            "view".to_string(),
            "merge:head-a".to_string(),
            "view".to_string(),
            "worktree-close:topic/sample-branch".to_string(),
            "tq-report".to_string(),
        ];
        expected_events.extend(expected_aftercare.iter().map(|event| event.to_string()));

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                events.borrow().clone(),
                post_hook_env.borrow().clone(),
            ),
            (
                Ok(MergeOutcome::Merged(snapshot(PrState::Merged, "head-a"))),
                expected_events,
                vec![
                    ("ARMYKNIFE_PR_NUMBER".to_string(), "42".to_string()),
                    ("ARMYKNIFE_PR_OWNER".to_string(), "sample-org".to_string()),
                    ("ARMYKNIFE_PR_REPO".to_string(), "sample-repo".to_string()),
                    (
                        "ARMYKNIFE_PR_URL".to_string(),
                        "https://github.com/sample-org/sample-repo/pull/42".to_string(),
                    ),
                    ("ARMYKNIFE_PR_HEAD_SHA".to_string(), "head-a".to_string()),
                ],
            ),
        );
    }

    #[rstest]
    #[case::already_merged(
        vec![snapshot(PrState::Merged, "head-a")],
        AsyncMergeResult::Merged {
            sha: Some("sample-merge".to_string()),
        },
        MergeOutcome::AlreadyMerged(snapshot(PrState::Merged, "head-a")),
        vec!["view", "tq-report"],
    )]
    #[case::enqueued(
        vec![
            snapshot(PrState::Open, "head-a"),
            snapshot(PrState::Open, "head-a"),
        ],
        AsyncMergeResult::Enqueued {
            message: Some("waiting for queue".to_string()),
        },
        MergeOutcome::Enqueued("waiting for queue".to_string()),
        vec!["view", "stack", "pre-pr-merge", "checks", "view", "merge:head-a"],
    )]
    #[tokio::test]
    async fn cli_merge_skips_post_hook_when_merge_is_not_confirmed(
        #[case] snapshots: Vec<PrSnapshot>,
        #[case] merge_result: AsyncMergeResult,
        #[case] expected_outcome: MergeOutcome,
        #[case] expected_events: Vec<&str>,
        events: Rc<RefCell<Vec<String>>>,
    ) {
        let client = FakePrMergeClient::new(snapshots, Rc::clone(&events), merge_result);
        let mut pre_merge_hook = |_: &[(&str, &str)]| {
            events.borrow_mut().push("pre-pr-merge".to_string());
            Ok(())
        };
        let hook_events = Rc::clone(&events);
        let mut post_merge_hook = move |hook_name: &str, _: &[(&str, &str)]| {
            hook_events.borrow_mut().push(hook_name.to_string());
            Ok(())
        };
        let result = run_cli_merge_with_aftercare(
            &client,
            &mut pre_merge_hook,
            CliMergeContext {
                owner: "sample-org",
                repo: "sample-repo",
                pr_number: 42,
                expected_head_sha: None,
            },
            |_| async { Ok(()) },
            |pr_url| {
                let task_events = Rc::clone(&events);
                async move {
                    if pr_url.is_some() {
                        task_events.borrow_mut().push("tq-report".to_string());
                    }
                }
            },
            &mut post_merge_hook,
            |_| {},
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                events.borrow().clone(),
            ),
            (
                Ok(expected_outcome),
                expected_events.into_iter().map(str::to_string).collect(),
            ),
        );
    }
}
