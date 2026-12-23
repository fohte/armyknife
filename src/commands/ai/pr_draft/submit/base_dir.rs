//! Submit steps that resolve the repository from a base directory instead of the
//! process working directory, which differs between the CLI and watch-web.

use std::path::Path;

use super::post_submit::{PrSeriesPostSubmitProcessor, SeriesSync, SubmitEffects};
use super::{
    ExpectedPullRequestTarget, HookRunner, ReviewRepositoryLanguageContext, SubmitArgs,
    SubmitContext, SubmitLockPolicy, run_impl_with_review_language_context,
};
use crate::infra::git;
use crate::infra::github::{PrBodyClient, PrClient, PrStackClient, RepoClient};

pub(super) struct SubmitRequest<'a> {
    args: &'a SubmitArgs,
    base_dir: &'a Path,
    // `None` records the created PR on the calling session, taken from the environment.
    review_session_id: Option<&'a str>,
    review_language_context: Option<ReviewRepositoryLanguageContext>,
    lock_policy: SubmitLockPolicy,
    expected_pr_target: Option<ExpectedPullRequestTarget>,
}

impl<'a> SubmitRequest<'a> {
    pub(super) fn for_cli(args: &'a SubmitArgs) -> Self {
        Self {
            args,
            base_dir: Path::new("."),
            review_session_id: None,
            review_language_context: None,
            lock_policy: SubmitLockPolicy::RequireUnlocked,
            expected_pr_target: None,
        }
    }

    pub(super) fn for_review(
        args: &'a SubmitArgs,
        session_cwd: &'a Path,
        session_id: &'a str,
        review_language_context: ReviewRepositoryLanguageContext,
        expected_pr_target: Option<ExpectedPullRequestTarget>,
    ) -> Self {
        Self {
            args,
            base_dir: session_cwd,
            review_session_id: Some(session_id),
            review_language_context: Some(review_language_context),
            lock_policy: SubmitLockPolicy::OwnedByReview,
            expected_pr_target,
        }
    }
}

pub(super) struct ExternalCalls<G, I, S, R> {
    pub(super) run_git: G,
    pub(super) repo_identity: I,
    pub(super) series_sync: S,
    pub(super) record_created_pr_url: R,
}

pub(super) async fn run_in_base_dir<G, I, S, R>(
    request: SubmitRequest<'_>,
    gh_client: &(impl PrBodyClient + PrClient + PrStackClient + RepoClient),
    run_hook: HookRunner<'_>,
    calls: ExternalCalls<G, I, S, R>,
    vibe_access_check: impl FnOnce(&str, &str) -> anyhow::Result<()>,
) -> anyhow::Result<String>
where
    G: Fn(&Path, &[&str]) -> anyhow::Result<String>,
    I: FnOnce(&Path) -> Option<(String, String)>,
    S: SeriesSync,
    R: Fn(Option<&str>, &str),
{
    let base_dir = request.base_dir;
    let review_session_id = request.review_session_id;
    let ExternalCalls {
        run_git,
        repo_identity,
        series_sync,
        record_created_pr_url,
    } = calls;
    let post_submit_processor = PrSeriesPostSubmitProcessor {
        base_dir,
        run_git: &run_git,
        series_sync: &series_sync,
    };
    let submit_effects = SubmitEffects {
        post_submit_processor: &post_submit_processor,
        record_created_pr_url: |url: &str| record_created_pr_url(review_session_id, url),
    };
    run_impl_with_review_language_context(
        request.args,
        gh_client,
        run_hook,
        |key, url| run_git(base_dir, &["config", "--local", key, url]).map(|_| ()),
        SubmitContext {
            current_repo_identity: || repo_identity(base_dir),
            review_language_context: request.review_language_context.as_ref(),
            lock_policy: request.lock_policy,
            expected_pr_target: request.expected_pr_target,
        },
        &submit_effects,
        vibe_access_check,
    )
    .await
}

pub(super) fn repo_identity_at(dir: &Path) -> Option<(String, String)> {
    let repo = git::open_repo_at(dir).ok()?;
    git::github_owner_and_repo(&repo).ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use rstest::rstest;

    use super::super::PrTarget;
    use super::super::post_submit::{SavedPrSeriesPlan, TqBranchMetadata};
    use super::super::tests::{
        SubmitClientStub, TestDraftDirectory, create_approved_draft, noop_hook, series_plan,
    };
    use super::*;
    use crate::commands::ai::pr_series_aftercare::{SubmitSyncFailure, SubmitSyncOutcome};

    type LinkCall = (Option<String>, String, String, String, String, String);

    #[derive(Default)]
    struct SeriesSyncSpy {
        calls: Mutex<Vec<LinkCall>>,
    }

    impl SeriesSync for &SeriesSyncSpy {
        async fn saved_plan(&self, metadata: &TqBranchMetadata) -> Option<SavedPrSeriesPlan> {
            Some(SavedPrSeriesPlan {
                task_id: metadata.task_id.clone(),
                plan: series_plan(1),
            })
        }

        async fn link_and_sync(
            &self,
            metadata: &TqBranchMetadata,
            target: &PrTarget,
            pr_url: &str,
            saved_plan: Option<SavedPrSeriesPlan>,
        ) -> std::result::Result<SubmitSyncOutcome, SubmitSyncFailure> {
            self.calls.lock().expect("series sync spy mutex").push((
                saved_plan.map(|saved| saved.task_id),
                metadata.task_id.clone(),
                metadata.checklist_item_id.clone(),
                target.owner.clone(),
                target.repo.clone(),
                pr_url.to_owned(),
            ));
            Ok(SubmitSyncOutcome::Synchronized)
        }
    }

    #[derive(Clone, Copy)]
    enum Origin {
        Cli,
        WatchWeb,
    }

    #[rstest]
    #[case::watch_web_same_repository(
        Origin::WatchWeb,
        "base-dir-match",
        Some(("sample-owner", "base-dir-match")),
        true
    )]
    #[case::watch_web_different_repository(
        Origin::WatchWeb,
        "base-dir-other",
        Some(("sample-owner", "unrelated-repository")),
        false
    )]
    #[case::watch_web_not_a_repository(Origin::WatchWeb, "base-dir-missing", None, false)]
    #[case::cli_same_repository(
        Origin::Cli,
        "base-dir-cli",
        Some(("sample-owner", "base-dir-cli")),
        true
    )]
    #[tokio::test]
    async fn submission_resolves_the_repository_from_the_base_directory(
        #[case] origin: Origin,
        #[case] repo: &str,
        #[case] base_repo: Option<(&str, &str)>,
        #[case] expected_post_submit: bool,
    ) {
        let _draft_directory = TestDraftDirectory::new("sample-owner", repo);
        let branch = "feature/session-cwd";
        let args = SubmitArgs {
            filepath: Some(create_approved_draft(
                "sample-owner",
                repo,
                branch,
                "Submit a sample change",
                "Body content",
            )),
            base: None,
            draft: false,
            no_review: false,
        };
        let session_cwd = Path::new("/workspace/sample-session");
        let language_context = ReviewRepositoryLanguageContext {
            expected_repo_id: format!("sample-owner/{repo}"),
            copier_answers_path: None,
        };
        let (request, base_dir, review_session_id) = match origin {
            Origin::Cli => {
                let mut request = SubmitRequest::for_cli(&args);
                // Without a context, the language check runs git in the process cwd.
                request.review_language_context = Some(language_context);
                (request, Path::new("."), None)
            }
            Origin::WatchWeb => (
                SubmitRequest::for_review(
                    &args,
                    session_cwd,
                    "sample-session",
                    language_context,
                    None,
                ),
                session_cwd,
                Some("sample-session"),
            ),
        };
        let client = SubmitClientStub::default();
        let series_sync = SeriesSyncSpy::default();
        let git_calls = Mutex::new(Vec::<(PathBuf, Vec<String>)>::new());
        let identity_dirs = Mutex::new(Vec::<PathBuf>::new());
        let recorded = Mutex::new(Vec::<(Option<String>, String)>::new());

        let result = run_in_base_dir(
            request,
            &client,
            &noop_hook,
            ExternalCalls {
                run_git: |dir: &Path, args: &[&str]| {
                    git_calls.lock().expect("git spy mutex").push((
                        dir.to_path_buf(),
                        args.iter().map(|arg| (*arg).to_owned()).collect(),
                    ));
                    Ok(match args.last() {
                        Some(key) if key.ends_with(".x-tq-task-id") => "sample-task-id",
                        Some(key) if key.ends_with(".x-tq-checklist-item-id") => "sample-leaf-id",
                        _ => "",
                    }
                    .to_owned())
                },
                repo_identity: |dir: &Path| {
                    identity_dirs
                        .lock()
                        .expect("identity spy mutex")
                        .push(dir.to_path_buf());
                    base_repo.map(|(owner, name)| (owner.to_owned(), name.to_owned()))
                },
                series_sync: &series_sync,
                record_created_pr_url: |session_id: Option<&str>, url: &str| {
                    recorded
                        .lock()
                        .expect("record spy mutex")
                        .push((session_id.map(str::to_owned), url.to_owned()));
                },
            },
            |_, _| Ok(()),
        )
        .await
        .map_err(|error| error.to_string());

        let pr_url = "https://github.com/sample-owner/sample-repository/pull/1".to_owned();
        let git_call = |args: &[&str]| {
            (
                base_dir.to_path_buf(),
                args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
            )
        };
        let (expected_git_calls, expected_link_calls) = if expected_post_submit {
            (
                vec![
                    git_call(&[
                        "config",
                        "--local",
                        "--get",
                        "branch.feature/session-cwd.x-tq-task-id",
                    ]),
                    git_call(&[
                        "config",
                        "--local",
                        "--get",
                        "branch.feature/session-cwd.x-tq-checklist-item-id",
                    ]),
                    git_call(&[
                        "config",
                        "--local",
                        "branch.feature/session-cwd.pr-url",
                        &pr_url,
                    ]),
                ],
                vec![(
                    Some("sample-task-id".to_owned()),
                    "sample-task-id".to_owned(),
                    "sample-leaf-id".to_owned(),
                    "sample-owner".to_owned(),
                    repo.to_owned(),
                    pr_url.clone(),
                )],
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let observed = (
            result,
            client
                .create_calls
                .lock()
                .expect("submit client mutex")
                .len(),
            identity_dirs.lock().expect("identity spy mutex").clone(),
            git_calls.lock().expect("git spy mutex").clone(),
            recorded.lock().expect("record spy mutex").clone(),
            series_sync
                .calls
                .lock()
                .expect("series sync spy mutex")
                .clone(),
        );

        assert_eq!(
            observed,
            (
                Ok(pr_url.clone()),
                1,
                vec![base_dir.to_path_buf()],
                expected_git_calls,
                vec![(review_session_id.map(str::to_owned), pr_url.clone())],
                expected_link_calls,
            ),
        );
    }
}
