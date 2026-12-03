mod auto;
mod install;
mod release;
mod self_check;
mod versions;

pub use versions::switch_to_kept;

pub async fn auto_update() {
    auto::auto_update().await;
}

pub fn do_update(args: &crate::cli::UpdateArgs) -> anyhow::Result<()> {
    install::do_update(args)
}
