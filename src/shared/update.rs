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
    FailureReason, ObservedFailure, ObservedFailureKind, RollbackJudgment, RollbackTrigger,
    judge_rollback,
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

pub async fn do_update(args: crate::cli::UpdateArgs) -> anyhow::Result<()> {
    run_blocking(move || install::do_update(&args)).await
}

async fn run_blocking<T: Send + 'static>(
    task: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    // self_update's blocking requests spend tokio's cooperative budget, which is not
    // replenished during a task poll: on the async task itself, the 65th request
    // busy-loops forever. Blocking threads have no budget.
    match tokio::task::spawn_blocking(task).await {
        Ok(result) => result,
        Err(error) => match error.try_into_panic() {
            // Keeps a panic recorded as a panic rather than as an ordinary command error.
            Ok(payload) => std::panic::resume_unwind(payload),
            Err(error) => Err(error.into()),
        },
    }
}
