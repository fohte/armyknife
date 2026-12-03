use std::future::Future;

use anyhow::Result;

use super::{SweepReport, codex_turn_status};

pub(super) async fn run_sweep_passes<P, C, M, Fut, R, W>(
    pause_enabled: bool,
    pause_pass: P,
    codex_status_pass: C,
    merged_close_pass: M,
    redelivery_pass: R,
    mut on_pass_failure: W,
) -> (
    SweepReport,
    codex_turn_status::CodexTurnUpdates,
    usize,
    usize,
)
where
    P: FnOnce() -> Result<SweepReport>,
    C: FnOnce() -> Result<codex_turn_status::CodexTurnUpdates>,
    M: FnOnce() -> Fut,
    Fut: Future<Output = Result<usize>>,
    R: FnOnce() -> Result<usize>,
    W: FnMut(&str),
{
    let report = if pause_enabled {
        recover_sweep_pass(
            pause_pass(),
            "agent.sweep.auto_pause_failed",
            "auto-pause failed",
            &mut on_pass_failure,
        )
    } else {
        SweepReport::default()
    };
    let codex_updates = recover_sweep_pass(
        codex_status_pass(),
        "agent.sweep.codex_status_failed",
        "Codex status failed",
        &mut on_pass_failure,
    );
    let merged_closed = recover_sweep_pass(
        merged_close_pass().await,
        "agent.sweep.sessions_read_failed",
        "merged-session close failed",
        &mut on_pass_failure,
    );
    // Runs last so it sees the sessions the other passes signaled or closed.
    let redelivery_started = recover_sweep_pass(
        redelivery_pass(),
        "agent.sweep.redelivery_failed",
        "undelivered notification redelivery failed",
        &mut on_pass_failure,
    );
    (report, codex_updates, merged_closed, redelivery_started)
}

pub(super) fn recover_sweep_pass<T, W>(
    result: Result<T>,
    event: &'static str,
    failure_label: &str,
    on_pass_failure: &mut W,
) -> T
where
    T: Default,
    W: FnMut(&str),
{
    match result {
        Ok(value) => value,
        Err(error) => {
            let error_chain = format!("{error:#}");
            tracing::warn!(event = event, error = %error_chain);
            let warning = format!("[armyknife] agent sweep: {failure_label}: {error_chain}");
            on_pass_failure(&warning);
            T::default()
        }
    }
}
