mod auto;
mod guard;
mod install;
mod judgment;
mod lock;
mod rejected;
mod release;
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

pub fn ensure_guard_for_current_version() {
    guard::ensure_guard_for_current_version();
}

pub fn run_update_guard() {
    guard::run_guard();
}

pub fn do_update(args: &crate::cli::UpdateArgs) -> anyhow::Result<()> {
    install::do_update(args)
}
