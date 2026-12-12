# Pull request merge

`a gh pr-merge <pr-number>` safely squash-merges an open PR after its optional `pre-pr-merge` hook and required checks succeed. It verifies that the head commit has not changed before merging; failures or a changed head stop the operation.

For stacked PRs, lower PRs must be merged before a PR above them can merge. GitHub may put the PR in a merge queue instead of confirming a merge immediately; an enqueued PR is reported as unmerged and does not trigger local cleanup.

If the asynchronous merge wait times out, the pending request targets a different head SHA, its expected head SHA is unavailable, or GitHub returns a different request UUID, an unstacked PR whose base does not require a merge queue falls back to synchronous merge using the previously confirmed head SHA. A stacked PR or a PR that requires a merge queue returns an error with the pending request UUID. Retrying a timeout waits on the same request and may time out again while it remains pending; retries after a head mismatch, unavailable head SHA, or UUID mismatch fail immediately.

After a confirmed merge, armyknife attempts to close the matching local worktree and agent session when its safety checks allow it. Cleanup is skipped if the caller's current directory is inside that worktree, a process in another pane of the same tmux window has its working directory there, or the process table cannot be read. Cleanup or post-merge hook failures are reported without undoing the GitHub merge. The `post-pr-merge` hook runs only after this command confirms the merge. Hook behavior is documented under [`pre-pr-merge`](../hooks.md#pre-pr-merge) and [`post-pr-merge`](../hooks.md#post-pr-merge) in `docs/hooks.md`.

When a merged PR is linked to a tq task and `tq` is available, armyknife prints the task number, status, and title after the merge. It also reports the linked task if the PR was already merged when the command started. A task lookup warning does not change the merge result.

If the PR was already merged before the command starts, armyknife reports success without closing a worktree because the branch may have been reused. Inside an agent session, the command requires vibe mode and repository access to be enabled; see [vibe mode](../agent/vibe-mode.md). Outside an agent session, repository vibe settings do not restrict it. Use `a gh pr-merge --help` for target-repository options.
