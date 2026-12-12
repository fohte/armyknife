# Pull request merge

`a gh pr-merge <pr-number>` safely squash-merges an open PR after its optional `pre-pr-merge` hook and required checks succeed. It verifies that the head commit has not changed before merging; failures or a changed head stop the operation.

For stacked PRs, lower PRs must be merged before a PR above them can merge. GitHub may put the PR in a merge queue instead of confirming a merge immediately; an enqueued PR is reported as unmerged and does not trigger local cleanup.

After a confirmed merge, armyknife attempts to close the matching local worktree and agent session when its safety checks allow it. Cleanup or post-merge hook failures are reported without undoing the GitHub merge. The `post-pr-merge` hook runs only after this command confirms the merge. Hook behavior is documented under [`pre-pr-merge`](../hooks.md#pre-pr-merge) and [`post-pr-merge`](../hooks.md#post-pr-merge) in `docs/hooks.md`.

If the PR was already merged before the command starts, armyknife reports success without closing a worktree because the branch may have been reused. Inside an agent session, the command requires vibe mode and repository access to be enabled. Outside an agent session, repository vibe settings do not restrict it. Use `a gh pr-merge --help` for target-repository options.
