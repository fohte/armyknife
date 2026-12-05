use anyhow::{Context, Result};

use super::{current_install, switch_to_kept_locked};
use crate::shared::update::rejected::write_rejected_version;
use crate::shared::update::versions::{UpdateLock, validate_version, versions_dir};

pub(in crate::shared::update) enum KeptRollback {
    Stale,
    Restored {
        rejection_result: Result<()>,
        process_stop_errors: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeptRollbackAction {
    Switch,
    AlreadyRestored,
    Stale,
}

struct KeptRollbackActionResult {
    action: KeptRollbackAction,
    process_stop_errors: Vec<String>,
}

pub(in crate::shared::update) fn switch_to_kept_and_reject(
    version: &str,
    rejected_version: &str,
    stop_processes: impl FnOnce() -> Vec<String>,
) -> Result<KeptRollback> {
    let version = validate_version(version)?.to_owned();
    let rejected_version = validate_version(rejected_version)?.to_owned();
    let root = versions_dir()?;
    with_rollback_update_lock(
        || UpdateLock::try_acquire(&root),
        || {
            let (_, current_version) = current_install(&root)?;
            let action = kept_rollback_action(&current_version, &version, &rejected_version);
            let action_result = run_kept_rollback_action(action, stop_processes, || {
                switch_to_kept_locked(&root, &version)
            })?;
            match action_result.action {
                KeptRollbackAction::Stale => return Ok(KeptRollback::Stale),
                KeptRollbackAction::Switch | KeptRollbackAction::AlreadyRestored => {}
            }
            Ok(KeptRollback::Restored {
                rejection_result: write_rejected_version(&root, &rejected_version),
                process_stop_errors: action_result.process_stop_errors,
            })
        },
    )
}

fn with_rollback_update_lock<L>(
    try_acquire: impl FnOnce() -> Result<Option<L>>,
    operation: impl FnOnce() -> Result<KeptRollback>,
) -> Result<KeptRollback> {
    let Some(_lock) = try_acquire()? else {
        anyhow::bail!("another update is in progress; automatic rollback was not attempted");
    };
    operation()
}

fn run_kept_rollback_action(
    action: KeptRollbackAction,
    stop_processes: impl FnOnce() -> Vec<String>,
    switch: impl FnOnce() -> Result<()>,
) -> Result<KeptRollbackActionResult> {
    match action {
        KeptRollbackAction::Stale => Ok(KeptRollbackActionResult {
            action: KeptRollbackAction::Stale,
            process_stop_errors: Vec::new(),
        }),
        KeptRollbackAction::AlreadyRestored => Ok(KeptRollbackActionResult {
            action: KeptRollbackAction::AlreadyRestored,
            process_stop_errors: stop_processes(),
        }),
        KeptRollbackAction::Switch => {
            let process_stop_errors = stop_processes();
            if process_stop_errors.is_empty() {
                switch()?;
            } else {
                switch().with_context(|| {
                    format!(
                        "hung processes could not be stopped: {}",
                        process_stop_errors.join("; ")
                    )
                })?;
            }
            Ok(KeptRollbackActionResult {
                action: KeptRollbackAction::Switch,
                process_stop_errors,
            })
        }
    }
}

fn kept_rollback_action(
    current_version: &str,
    restored_version: &str,
    rejected_version: &str,
) -> KeptRollbackAction {
    if current_version == rejected_version {
        KeptRollbackAction::Switch
    } else if current_version == restored_version {
        KeptRollbackAction::AlreadyRestored
    } else {
        KeptRollbackAction::Stale
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use rstest::rstest;

    use super::{
        KeptRollback, KeptRollbackAction, kept_rollback_action, run_kept_rollback_action,
        with_rollback_update_lock,
    };

    #[rstest]
    #[case::still_on_rejected_version("2.0.0", "1.9.0", "2.0.0", KeptRollbackAction::Switch)]
    #[case::restored_before_worker_restarted(
        "1.9.0",
        "1.9.0",
        "2.0.0",
        KeptRollbackAction::AlreadyRestored
    )]
    #[case::superseded_by_another_version("2.1.0", "1.9.0", "2.0.0", KeptRollbackAction::Stale)]
    fn classifies_kept_rollback_state(
        #[case] current_version: &str,
        #[case] restored_version: &str,
        #[case] rejected_version: &str,
        #[case] expected: KeptRollbackAction,
    ) {
        assert_eq!(
            kept_rollback_action(current_version, restored_version, rejected_version),
            expected,
        );
    }

    #[rstest]
    #[case::switch(
        KeptRollbackAction::Switch,
        KeptRollbackAction::Switch,
        vec![],
        vec!["stop", "switch"]
    )]
    #[case::already_restored(
        KeptRollbackAction::AlreadyRestored,
        KeptRollbackAction::AlreadyRestored,
        vec![],
        vec!["stop"]
    )]
    #[case::stale(
        KeptRollbackAction::Stale,
        KeptRollbackAction::Stale,
        vec![],
        vec![]
    )]
    #[case::stop_failure_still_switches(
        KeptRollbackAction::Switch,
        KeptRollbackAction::Switch,
        vec!["process 19: synthetic stop failure".to_owned()],
        vec!["stop", "switch"]
    )]
    fn checks_staleness_before_stopping_or_switching(
        #[case] action: KeptRollbackAction,
        #[case] expected_action: KeptRollbackAction,
        #[case] expected_stop_errors: Vec<String>,
        #[case] expected_calls: Vec<&str>,
    ) {
        let calls = RefCell::new(Vec::new());
        let result = run_kept_rollback_action(
            action,
            || {
                calls.borrow_mut().push("stop");
                expected_stop_errors.clone()
            },
            || {
                calls.borrow_mut().push("switch");
                Ok(())
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (
                result.map(|result| (result.action, result.process_stop_errors)),
                calls.into_inner(),
            ),
            (Ok((expected_action, expected_stop_errors)), expected_calls,),
        );
    }

    #[test]
    fn does_not_wait_or_stop_when_an_update_lock_is_busy() {
        let operation_called = RefCell::new(false);
        let result = with_rollback_update_lock(
            || Ok(None::<()>),
            || {
                *operation_called.borrow_mut() = true;
                Ok(KeptRollback::Stale)
            },
        )
        .map(|_| ())
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, *operation_called.borrow()),
            (
                Err(
                    "another update is in progress; automatic rollback was not attempted"
                        .to_owned()
                ),
                false,
            ),
        );
    }
}
