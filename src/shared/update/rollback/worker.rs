use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use anyhow::Result;
use indoc::formatdoc;

use super::{RollbackState, current_time_secs, read_state, remove_state, with_lock};
use crate::infra::tq::TqClient;
use crate::shared::dirs;

#[derive(Debug, PartialEq, Eq)]
struct WorkerOutcome {
    restored_version: Option<String>,
    manual_action: bool,
    result_detail: String,
}

fn worker_outcome(
    previous_version: &str,
    rollback_result: Result<super::super::install::KeptRollback>,
) -> Option<WorkerOutcome> {
    match rollback_result {
        Ok(super::super::install::KeptRollback::Stale) => None,
        Ok(super::super::install::KeptRollback::Restored {
            rejection_result: Ok(()),
        }) => Some(WorkerOutcome {
            restored_version: Some(previous_version.to_owned()),
            manual_action: false,
            result_detail: "前のバージョンの self-check に通過し、復元した".to_owned(),
        }),
        Ok(super::super::install::KeptRollback::Restored {
            rejection_result: Err(error),
        }) => Some(WorkerOutcome {
            restored_version: Some(previous_version.to_owned()),
            manual_action: true,
            result_detail: format!(
                "前のバージョンに戻したが、不良バージョンを自動更新の対象外にできなかった: {error}"
            ),
        }),
        Err(error) => Some(WorkerOutcome {
            restored_version: None,
            manual_action: true,
            result_detail: format!("自動ロールバックを実行できなかった: {error:#}"),
        }),
    }
}

pub(super) fn run_worker() {
    if !dirs::is_release_build() {
        return;
    }
    let Some(root) = dirs::armyknife_state_dir() else {
        return;
    };
    let state = match with_lock(&root, || read_state(&root)) {
        Ok(Some(state)) if state.rollback_started => state,
        Ok(_) => return,
        Err(error) => {
            report_failure(
                &root,
                None,
                &format!("failed to read rollback state: {error}"),
            );
            return;
        }
    };

    let rollback_result = super::super::install::switch_to_kept_and_reject(
        &state.previous_version,
        &state.bad_version,
    );
    let Some(outcome) = worker_outcome(&state.previous_version, rollback_result) else {
        if let Err(error) = clear_tracking_state(&root, &state) {
            tracing::warn!(%error, "failed to clear superseded automatic rollback state");
        }
        return;
    };

    if let Err(error) = clear_tracking_state(&root, &state) {
        tracing::warn!(%error, "failed to clear completed automatic rollback state");
    }
    create_alert_task(
        &root,
        &state,
        outcome.restored_version.as_deref(),
        outcome.manual_action,
        &outcome.result_detail,
    );
}

fn clear_tracking_state(root: &Path, completed_state: &RollbackState) -> Result<()> {
    with_lock(root, || {
        let Some(state) = read_state(root)? else {
            return Ok(());
        };
        if state.bad_version == completed_state.bad_version
            && state.activated_at == completed_state.activated_at
            && state.activated_at_ms == completed_state.activated_at_ms
        {
            remove_state(root)?;
        }
        Ok(())
    })
}

fn create_alert_task(
    root: &Path,
    state: &RollbackState,
    restored_version: Option<&str>,
    manual_action: bool,
    result_detail: &str,
) {
    let title = format!(
        "armyknife auto-rollback: {} failed repeatedly",
        state.bad_version
    );
    let description = alert_description(state, restored_version, result_detail);
    let Some(client) = TqClient::detect() else {
        report_failure(
            root,
            Some(&state.bad_version),
            &format!(
                "tq is not available; alert task was not created; {result_detail}; last error: {}",
                state.last_error.as_deref().unwrap_or("unknown"),
            ),
        );
        return;
    };
    match client.create_alert_task(&title, &description) {
        Ok(()) => {
            let action = if manual_action {
                "manual action is required"
            } else {
                "rollback succeeded"
            };
            eprintln!(
                "armyknife automatic rollback for version {} finished; {action}; tq alert created",
                state.bad_version
            );
            tracing::warn!(bad_version = %state.bad_version, restored = restored_version.unwrap_or("none"), manual_action, "automatic rollback finished and tq alert was created");
        }
        Err(error) => report_failure(
            root,
            Some(&state.bad_version),
            &format!(
                "tq alert task could not be created: {error}; {result_detail}; last error: {}",
                state.last_error.as_deref().unwrap_or("unknown"),
            ),
        ),
    }
}

fn alert_description(
    state: &RollbackState,
    restored_version: Option<&str>,
    result_detail: &str,
) -> String {
    let restored = restored_version.unwrap_or("なし。手動対応が必要");
    formatdoc! {"
        ## なぜやるか

        armyknife のバージョン {} で、同じコマンドの失敗が {} 回連続して発生した

        ## やること

        自動ロールバックの結果: {result_detail}
        失敗したバージョン: {}
        復元したバージョン: {restored}
        最後のエラー: {}

        ## 完了条件

        - [ ] ロールバック結果を確認する
        ",
        state.bad_version,
        state.consecutive_failures,
        state.bad_version,
        state.last_error.as_deref().unwrap_or("unknown"),
    }
}

fn report_failure(root: &Path, bad_version: Option<&str>, detail: &str) {
    let detail = detail.replace(['\n', '\r'], " ");
    let line = format!(
        "armyknife automatic rollback{} needs attention: {detail}",
        bad_version
            .map(|version| format!(" for version {version}"))
            .unwrap_or_default(),
    );
    eprintln!("{line}");
    tracing::error!(%line, "automatic rollback alert fallback");
    if let Err(error) = append_log(root, &line) {
        tracing::warn!(%error, "failed to append automatic rollback details to the state log");
    }
}

fn append_log(root: &Path, line: &str) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let path = root.join("update-rollback.log");
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{} {line}", current_time_secs())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use indoc::formatdoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::RollbackState;
    use super::{WorkerOutcome, alert_description, clear_tracking_state, worker_outcome};

    #[fixture]
    fn directory() -> TempDir {
        TempDir::new().unwrap()
    }

    fn initial_state() -> RollbackState {
        RollbackState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at: 100,
            activated_at_ms: Some(100_000),
            previous_error_fingerprints: Some(BTreeSet::new()),
            consecutive_failures: 0,
            last_error: None,
            rollback_started: false,
            rollback_started_at: None,
            rollback_worker_pid: None,
        }
    }

    #[rstest]
    fn worker_outcome_reports_a_refused_self_check() {
        assert_eq!(
            worker_outcome("1.9.0", Err(anyhow::anyhow!("self-check failed"))),
            Some(WorkerOutcome {
                restored_version: None,
                manual_action: true,
                result_detail: "自動ロールバックを実行できなかった: self-check failed".to_owned(),
            }),
        );
    }

    #[rstest]
    fn worker_outcome_reports_a_successful_restoration() {
        assert_eq!(
            worker_outcome(
                "1.9.0",
                Ok(super::super::super::install::KeptRollback::Restored {
                    rejection_result: Ok(()),
                }),
            ),
            Some(WorkerOutcome {
                restored_version: Some("1.9.0".to_owned()),
                manual_action: false,
                result_detail: "前のバージョンの self-check に通過し、復元した".to_owned(),
            }),
        );
    }

    #[rstest]
    fn worker_outcome_ignores_a_newer_version_that_superseded_the_rollback() {
        assert_eq!(
            worker_outcome(
                "1.9.0",
                Ok(super::super::super::install::KeptRollback::Stale),
            ),
            None,
        );
    }

    #[rstest]
    #[case::restored_version(Some("1.9.0"), "1.9.0")]
    #[case::manual_action_required(None, "なし。手動対応が必要")]
    fn alert_description_matches_the_task_template_and_names_both_versions_and_last_error(
        #[case] restored_version: Option<&str>,
        #[case] restored_description: &str,
    ) {
        let state = RollbackState {
            consecutive_failures: 3,
            last_error: Some("fixture inspect: synthetic failure".to_owned()),
            ..initial_state()
        };

        let expected = formatdoc! {"
            ## なぜやるか

            armyknife のバージョン 9.8.7 で、同じコマンドの失敗が 3 回連続して発生した

            ## やること

            自動ロールバックの結果: 前のバージョンを復元した
            失敗したバージョン: 9.8.7
            復元したバージョン: {restored_description}
            最後のエラー: fixture inspect: synthetic failure

            ## 完了条件

            - [ ] ロールバック結果を確認する
            "};

        assert_eq!(
            alert_description(&state, restored_version, "前のバージョンを復元した"),
            expected,
        );
    }

    #[rstest]
    fn rollback_cleanup_preserves_tracking_for_a_newer_activation(directory: TempDir) {
        let root = directory.path();
        let completed_state = initial_state();
        super::super::store_tracking(root, "2.0.0", "3.0.0", 200, 200_000).unwrap();
        clear_tracking_state(root, &completed_state).unwrap();

        assert_eq!(
            super::super::read_state(root).unwrap(),
            Some(super::super::new_tracking_state(
                "2.0.0",
                "3.0.0",
                200,
                200_000,
                BTreeSet::new(),
            )),
        );
    }
}
