mod auto;
mod install;
mod lock;
mod release;
mod rollback;
mod self_check;
mod versions;

pub use install::switch_to_kept;

pub async fn auto_update() {
    auto::auto_update().await;
}

pub fn record_process_exit(version: &str, error: Option<&str>) {
    rollback::record_process_exit(version, error);
}

pub fn exit_with_message(code: i32, message: &str) -> ! {
    record_process_exit(env!("CARGO_PKG_VERSION"), (code != 0).then_some(message));
    std::process::exit(code)
}

pub fn run_rollback_worker() {
    rollback::run_worker();
}

pub fn do_update(args: &crate::cli::UpdateArgs) -> anyhow::Result<()> {
    install::do_update(args)
}
