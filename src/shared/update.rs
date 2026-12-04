mod auto;
mod install;
mod judgment;
mod lock;
mod rejected;
mod release;
mod rollback;
mod self_check;
mod versions;

pub use install::switch_to_kept;
pub use judgment::{
    FailureReason, ObservedFailure, ObservedFailureKind, PreviousVersionErrors, RollbackJudgment,
    RollbackTrigger, judge_rollback,
};

pub async fn auto_update() {
    auto::auto_update().await;
}

pub fn record_active_install_location() {
    install::record_active_install_location();
}

pub fn record_process_exit(version: &str) {
    rollback::record_process_exit(version);
}

pub fn run_rollback_worker() {
    rollback::run_worker();
}

pub fn do_update(args: &crate::cli::UpdateArgs) -> anyhow::Result<()> {
    install::do_update(args)
}
