use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use indoc::formatdoc;

use super::{GuardState, current_time_millis};
use crate::infra::tq::TqClient;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RollbackOutcome {
    pub(super) restored_version: Option<String>,
    pub(super) manual_action: bool,
    pub(super) detail: String,
}

pub(super) fn create_alert_task(state_dir: &Path, state: &GuardState, outcome: RollbackOutcome) {
    let title = format!("armyknife auto-rollback: {} failed", state.bad_version);
    let description = alert_description(state, &outcome);
    let Some(client) = TqClient::detect() else {
        report_failure(
            state_dir,
            &format!(
                "tq is not available; alert task was not created; {}; last error: {}",
                outcome.detail,
                state.last_error.as_deref().unwrap_or("unknown"),
            ),
        );
        return;
    };
    match client.create_alert_task(&title, &description) {
        Ok(()) => {
            let action = if outcome.manual_action {
                "manual action is required"
            } else {
                "rollback succeeded"
            };
            eprintln!(
                "armyknife automatic rollback for version {} finished; {action}; tq alert created",
                state.bad_version
            );
            tracing::warn!(
                bad_version = %state.bad_version,
                restored = outcome.restored_version.as_deref().unwrap_or("none"),
                manual_action = outcome.manual_action,
                "automatic rollback finished and tq alert was created"
            );
        }
        Err(error) => report_failure(
            state_dir,
            &format!(
                "tq alert task could not be created: {error}; {}; last error: {}",
                outcome.detail,
                state.last_error.as_deref().unwrap_or("unknown"),
            ),
        ),
    }
}

fn alert_description(state: &GuardState, outcome: &RollbackOutcome) -> String {
    let reason = if state.guard_restart_abandoned {
        "見張り役の起動が繰り返し失敗し、監視を継続できなくなった"
    } else {
        "更新直後の自己検査または実行結果の監視が失敗した"
    };
    let restored = outcome
        .restored_version
        .as_deref()
        .unwrap_or("なし。手動対応が必要");
    formatdoc! {"
        ## なぜやるか

        armyknife のバージョン {} で、{reason}

        ## やること

        自動ロールバックの結果: {}
        失敗したバージョン: {}
        復元したバージョン: {restored}
        最後のエラー: {}

        ## 完了条件

        - [ ] ロールバック結果を確認する
        ",
        state.bad_version,
        outcome.detail,
        state.bad_version,
        state.last_error.as_deref().unwrap_or("unknown"),
    }
}

fn report_failure(state_dir: &Path, detail: &str) {
    let detail = detail.replace(['\n', '\r'], " ");
    let line = format!("armyknife automatic rollback needs attention: {detail}");
    eprintln!("{line}");
    tracing::error!(%line, "automatic rollback alert fallback");
    if let Err(error) = append_log(state_dir, &line) {
        tracing::warn!(%error, "failed to append automatic rollback details to the state log");
    }
}

fn append_log(state_dir: &Path, line: &str) -> io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let path = state_dir.join("update-rollback.log");
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{} {line}", current_time_millis())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use indoc::formatdoc;
    use rstest::rstest;
    use tempfile::TempDir;

    use super::super::GuardState;
    use super::{RollbackOutcome, alert_description, report_failure};

    fn state() -> GuardState {
        GuardState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at_ms: 1_000,
            previous_error_fingerprints: BTreeSet::new(),
            observed_failures: Vec::new(),
            last_error: Some("fixture inspect: synthetic failure".to_owned()),
            guard_pid: None,
            guard_process_start_time: None,
            guard_supported: Some(true),
            candidate_self_check_passed: false,
            guard_failure_count: 0,
            guard_last_failure_ms: None,
            guard_restart_abandoned: false,
        }
    }

    #[rstest]
    #[case::restored(Some("9.8.6"), "9.8.6")]
    #[case::manual_action(None, "なし。手動対応が必要")]
    fn alert_names_restored_version(
        #[case] restored_version: Option<&str>,
        #[case] expected_restored: &str,
    ) {
        let description = alert_description(
            &state(),
            &RollbackOutcome {
                restored_version: restored_version.map(str::to_owned),
                manual_action: restored_version.is_none(),
                detail: "自動ロールバックを実行できなかった".to_owned(),
            },
        );
        let expected = formatdoc! {"
            ## なぜやるか

            armyknife のバージョン 9.8.7 で、更新直後の自己検査または実行結果の監視が失敗した

            ## やること

            自動ロールバックの結果: 自動ロールバックを実行できなかった
            失敗したバージョン: 9.8.7
            復元したバージョン: {expected_restored}
            最後のエラー: fixture inspect: synthetic failure

            ## 完了条件

            - [ ] ロールバック結果を確認する
            "};
        assert_eq!(description, expected);
    }

    #[test]
    fn alert_explains_when_guard_restarts_were_abandoned() {
        let mut state = state();
        state.guard_restart_abandoned = true;
        let outcome = RollbackOutcome {
            restored_version: None,
            manual_action: true,
            detail: "見張り役の起動が5回失敗したため再試行を停止した".to_owned(),
        };

        assert_eq!(
            alert_description(&state, &outcome),
            formatdoc! {"
                ## なぜやるか

                armyknife のバージョン 9.8.7 で、見張り役の起動が繰り返し失敗し、監視を継続できなくなった

                ## やること

                自動ロールバックの結果: 見張り役の起動が5回失敗したため再試行を停止した
                失敗したバージョン: 9.8.7
                復元したバージョン: なし。手動対応が必要
                最後のエラー: fixture inspect: synthetic failure

                ## 完了条件

                - [ ] ロールバック結果を確認する
                "}
        );
    }

    #[test]
    fn reports_alert_failure_to_the_log_file() {
        let directory = TempDir::new().unwrap();
        report_failure(directory.path(), "synthetic alert");

        let line = std::fs::read_to_string(directory.path().join("update-rollback.log")).unwrap();
        let normalized = format!(
            "<timestamp> {}",
            line.trim_end()
                .split_once(' ')
                .map_or("", |(_, detail)| detail)
        );
        assert_eq!(
            normalized,
            "<timestamp> armyknife automatic rollback needs attention: synthetic alert",
        );
    }
}
