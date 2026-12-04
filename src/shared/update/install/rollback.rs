use anyhow::Result;

use super::{current_install, switch_to_kept_locked};
use crate::shared::update::rejected::write_rejected_version;
use crate::shared::update::versions::{UpdateLock, validate_version, versions_dir};

pub(in crate::shared::update) enum KeptRollback {
    Stale,
    Restored { rejection_result: Result<()> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeptRollbackAction {
    Switch,
    AlreadyRestored,
    Stale,
}

pub(in crate::shared::update) fn switch_to_kept_and_reject(
    version: &str,
    rejected_version: &str,
    before_switch: impl FnOnce() -> Result<()>,
) -> Result<KeptRollback> {
    let version = validate_version(version)?.to_owned();
    let rejected_version = validate_version(rejected_version)?.to_owned();
    let root = versions_dir()?;
    with_rollback_update_lock(
        || UpdateLock::try_acquire(&root),
        || {
            let (_, current_version) = current_install(&root)?;
            let action = kept_rollback_action(&current_version, &version, &rejected_version);
            match run_kept_rollback_action(action, before_switch, || {
                switch_to_kept_locked(&root, &version)
            })? {
                KeptRollbackAction::Stale => return Ok(KeptRollback::Stale),
                KeptRollbackAction::Switch | KeptRollbackAction::AlreadyRestored => {}
            }
            Ok(KeptRollback::Restored {
                rejection_result: write_rejected_version(&root, &rejected_version),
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
    before_switch: impl FnOnce() -> Result<()>,
    switch: impl FnOnce() -> Result<()>,
) -> Result<KeptRollbackAction> {
    match action {
        KeptRollbackAction::Stale => Ok(KeptRollbackAction::Stale),
        KeptRollbackAction::AlreadyRestored => {
            before_switch()?;
            Ok(KeptRollbackAction::AlreadyRestored)
        }
        KeptRollbackAction::Switch => {
            before_switch()?;
            switch()?;
            Ok(KeptRollbackAction::Switch)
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
        vec!["stop", "switch"]
    )]
    #[case::already_restored(
        KeptRollbackAction::AlreadyRestored,
        KeptRollbackAction::AlreadyRestored,
        vec!["stop"]
    )]
    #[case::stale(KeptRollbackAction::Stale, KeptRollbackAction::Stale, vec![])]
    fn checks_staleness_before_stopping_or_switching(
        #[case] action: KeptRollbackAction,
        #[case] expected_action: KeptRollbackAction,
        #[case] expected_calls: Vec<&str>,
    ) {
        let calls = RefCell::new(Vec::new());
        let result = run_kept_rollback_action(
            action,
            || {
                calls.borrow_mut().push("stop");
                Ok(())
            },
            || {
                calls.borrow_mut().push("switch");
                Ok(())
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, calls.into_inner()),
            (Ok(expected_action), expected_calls),
        );
    }

    #[test]
    fn does_not_switch_when_stopping_processes_fails() {
        let calls = RefCell::new(Vec::new());
        let result = run_kept_rollback_action(
            KeptRollbackAction::Switch,
            || {
                calls.borrow_mut().push("stop");
                Err(anyhow::anyhow!("synthetic stop failure"))
            },
            || {
                calls.borrow_mut().push("switch");
                Ok(())
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, calls.into_inner()),
            (Err("synthetic stop failure".to_owned()), vec!["stop"]),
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
