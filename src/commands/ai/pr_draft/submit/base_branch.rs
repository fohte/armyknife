use super::PrTarget;
use crate::infra::github::{PrClient, PrState};

/// Pick the base branch to submit with: `flag`, then the one `recorded` in the
/// draft when creating a PR. `None` means no explicit base.
pub(super) async fn resolve_base_branch(
    gh_client: &impl PrClient,
    target: &PrTarget,
    flag: Option<&str>,
    recorded: Option<&str>,
    update_target: Option<u64>,
) -> anyhow::Result<Option<String>> {
    let (None, Some(recorded), None) = (flag, recorded, update_target) else {
        return Ok(flag.map(str::to_string));
    };

    // The lower PR can be merged while the draft waits for review, leaving a
    // branch that is deleted or no longer updated.
    let lower_pr = gh_client
        .get_pr_for_branch(&target.owner, &target.repo, recorded)
        .await?;
    if lower_pr.is_some_and(|pr| pr.state == PrState::Merged) {
        eprintln!(
            "Warning: The pull request of the recorded base branch {recorded} is already merged; using the default branch."
        );
        return Ok(None);
    }
    Ok(Some(recorded.to_string()))
}
