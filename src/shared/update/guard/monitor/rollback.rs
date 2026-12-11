use anyhow::Result;

use super::super::alert::{RollbackOutcome, create_alert_task};
use super::super::{GuardState, ObservedFailureRecord, read_state, with_lock, write_state};

pub(super) fn rollback(
    state_dir: &std::path::Path,
    mut state: GuardState,
    hung_runs: Vec<ObservedFailureRecord>,
    failure: Option<String>,
) {
    state.last_error = failure;
    let stored = with_lock(state_dir, || {
        let Some(current) = read_state(state_dir)? else {
            return Ok(false);
        };
        if !super::same_tracking_window(&state, &current) {
            return Ok(false);
        }
        write_state(state_dir, &state)?;
        Ok(true)
    });
    let stored = match stored {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(%error, "failed to record update guard failure");
            return;
        }
    };
    if !stored {
        return;
    }

    let result = crate::shared::update::install::switch_to_kept_and_reject(
        &state.previous_version,
        &state.bad_version,
        || super::process::stop_hung_processes(&hung_runs),
    );
    let Some(outcome) = rollback_outcome(&state.previous_version, result) else {
        if let Err(error) = super::clear_state_if_current(state_dir, &state) {
            tracing::warn!(%error, "failed to clear stale update guard state");
        }
        return;
    };
    if outcome.restored_version.is_some() && !outcome.manual_action {
        tracing::info!(version = %state.bad_version, "update guard restored the previous version");
    }

    if let Err(error) = super::clear_state_if_current(state_dir, &state) {
        tracing::warn!(%error, "failed to clear completed update guard state");
    }
    create_alert_task(state_dir, &state, outcome);
}

fn rollback_outcome(
    previous_version: &str,
    result: Result<crate::shared::update::install::KeptRollback>,
) -> Option<RollbackOutcome> {
    match result {
        Ok(crate::shared::update::install::KeptRollback::Stale) => None,
        Ok(crate::shared::update::install::KeptRollback::Restored {
            rejection_result,
            process_stop_errors,
        }) => {
            let (rejection_failed, detail) = match rejection_result {
                Ok(()) => (false, "前のバージョンに復元した".to_owned()),
                Err(error) => (
                    true,
                    format!("前のバージョンに戻したが、自動更新の対象外にできなかった: {error}"),
                ),
            };
            let detail = if process_stop_errors.is_empty() {
                detail
            } else {
                format!(
                    "{detail}; ハングしたプロセスを停止できなかった: {}",
                    process_stop_errors.join("; ")
                )
            };
            Some(RollbackOutcome {
                restored_version: Some(previous_version.to_owned()),
                manual_action: rejection_failed || !process_stop_errors.is_empty(),
                detail,
            })
        }
        Err(error) => Some(RollbackOutcome {
            restored_version: None,
            manual_action: true,
            detail: format!("自動ロールバックを実行できなかった: {error:#}"),
        }),
    }
}

pub(super) fn failure_reason_label(reason: crate::shared::update::FailureReason) -> &'static str {
    match reason {
        crate::shared::update::FailureReason::Panic => "panic",
        crate::shared::update::FailureReason::NewError => "new error",
        crate::shared::update::FailureReason::AbnormalExit => "abnormal exit",
        crate::shared::update::FailureReason::Hung => "hung",
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::rollback_outcome;

    #[derive(Clone, Copy)]
    enum RollbackCase {
        Restored,
        RejectionFailed,
        Stale,
        SwitchFailed,
        StopFailed,
    }

    #[rstest]
    #[case::restored(
        RollbackCase::Restored,
        Some((Some("9.8.6"), false, "前のバージョンに復元した"))
    )]
    #[case::rejection_failed(
        RollbackCase::RejectionFailed,
        Some((Some("9.8.6"), true, "前のバージョンに戻したが、自動更新の対象外にできなかった: synthetic marker failure"))
    )]
    #[case::stop_failed(
        RollbackCase::StopFailed,
        Some((
            Some("9.8.6"),
            true,
            "前のバージョンに復元した; ハングしたプロセスを停止できなかった: process 19: synthetic stop failure"
        ))
    )]
    #[case::stale(RollbackCase::Stale, None)]
    #[case::switch_failed(
        RollbackCase::SwitchFailed,
        Some((None, true, "自動ロールバックを実行できなかった: synthetic switch failure"))
    )]
    fn maps_restore_results_to_alert_outcomes(
        #[case] rollback_case: RollbackCase,
        #[case] expected: Option<(Option<&str>, bool, &str)>,
    ) {
        let result = match rollback_case {
            RollbackCase::Restored => Ok(crate::shared::update::install::KeptRollback::Restored {
                rejection_result: Ok(()),
                process_stop_errors: Vec::new(),
            }),
            RollbackCase::RejectionFailed => {
                Ok(crate::shared::update::install::KeptRollback::Restored {
                    rejection_result: Err(anyhow::anyhow!("synthetic marker failure")),
                    process_stop_errors: Vec::new(),
                })
            }
            RollbackCase::StopFailed => {
                Ok(crate::shared::update::install::KeptRollback::Restored {
                    rejection_result: Ok(()),
                    process_stop_errors: vec!["process 19: synthetic stop failure".to_owned()],
                })
            }
            RollbackCase::Stale => Ok(crate::shared::update::install::KeptRollback::Stale),
            RollbackCase::SwitchFailed => Err(anyhow::anyhow!("synthetic switch failure")),
        };

        assert_eq!(
            rollback_outcome("9.8.6", result).map(|outcome| (
                outcome.restored_version,
                outcome.manual_action,
                outcome.detail,
            )),
            expected.map(|(restored, manual_action, detail)| (
                restored.map(str::to_owned),
                manual_action,
                detail.to_owned(),
            )),
        );
    }
}
