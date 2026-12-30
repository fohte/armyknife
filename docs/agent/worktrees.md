# Agent worktrees

`a agent new --worktree` starts an agent in a separate Git worktree, branch, and tmux window. This keeps parallel work isolated while letting armyknife track the session alongside its worktree.

## Start work in a worktree

```sh
a agent new --worktree=sample-feature --prompt "Implement the sample feature"
```

The branch name is resolved using the configured `agent.worktree.branch_prefix` (default: `fohte/`). When the branch already exists locally or on `origin`, armyknife checks it out; if it is already attached to a linked worktree, that worktree is reused. Otherwise, armyknife creates a branch from `--from` or the repository's `origin/main` or `origin/master` branch. Omitting the branch generates one from the prompt.

A linked worktree is not reused while a session uses it, as defined in [Close or keep a worktree](#close-or-keep-a-worktree) and including the caller's own session, or while another launch in it is running or succeeded within the last 60 seconds. The command then fails before running any hook or opening a window; choose a different branch name, or close the session with `a agent close <session-id> --keep-worktree`. Outside watch-web, a session started without a prompt is not recorded as live until its first prompt, so its worktree can be reused once those 60 seconds have passed.

A watch-web launch with an explicit `branch` uses only a branch whose name exactly matches the request; if no local or origin branch matches after fetching, the launch fails. It reuses the matching linked worktree even while a session uses it or another launch is recent. A newly created worktree or an idle reused worktree is fast-forwarded to `origin` when possible. It skips the fast-forward while the worktree is in use, a launch is recent, or usage cannot be determined. This exception does not change `a agent new --worktree`.

When starting from an existing branch, the initial prompt uses `origin/<base>` from the first open pull request for that branch in this repository. If GitHub returns no open pull request, it uses `origin/main` or `origin/master`, whichever is available. If the PR base cannot be determined, the session starts without a `Base:` line. This includes authentication failures, errors reading the GitHub owner and repository from `origin`, API errors, and timeouts. The GitHub API request times out after five seconds. This applies whether armyknife creates a worktree or reuses one, from the CLI or watch-web.

The new worktree is placed under the repository's configured `agent.worktree.dir`. Use `a config get agent.worktree` to inspect effective settings and `docs/config-schema.json` for their descriptions and defaults.

Worktree sessions use `agent.worktree.layout` for their tmux window. For a Codex launch, panes configured with `claude` are changed to plain `codex`; existing `codex` panes and other commands are left as configured. See [profiles](profiles.md) for how the engine and launch settings are selected.

Creation in the same repository is serialized through the worktree hooks. New worktrees run `post-worktree-create` followed by `pre-session-start`; reusing a worktree runs only `pre-session-start`. A hook failure rolls back a worktree created by that invocation. See [the hook contracts](../hooks.md#post-worktree-create) and [session startup hook](../hooks.md#pre-session-start).

`--force` skips reuse and creates or resets the requested branch from its base. Use it only when that reset is intended. If startup hooks fail after resetting a pre-existing local branch, armyknife attempts to restore its previous tip.

For the exact option list, run `a agent new --help`.

## Close or keep a worktree

Closing a session ID closes that session and removes its linked worktree and branch when no other tracked session uses them. Armyknife treats another session as a worktree user when its recorded cwd is inside that worktree and its pane is not confirmed dead; unknown pane liveness also counts as use. The recorded cwd is set at session creation and does not change when the agent later runs `cd`. If another session uses the same worktree, armyknife closes only the target session and keeps the worktree, even with `--force`. Pass `--keep-worktree` to close just the session and retain the checkout; it applies only when the target resolves to a session ID and cannot be combined with `--skip-hooks`. Closing by worktree name or path closes eligible tracked sessions in that worktree, then removes the checkout and branch. Active or recently updated sessions, pending work, and unsent drafts can prevent closure; use [session commands](sessions.md) for session-specific close behavior.

```sh
a agent close sample-feature
a agent close sample-session --keep-worktree
```

If removing a worktree would leave living child sessions running, choose whether to close them with `--children close` or keep them with `--children keep`. `--force` bypasses dirty-worktree and unmerged-branch checks, but not the shared-session guard or the final branch-identity check before deletion. See [session close safety](sessions.md) for the related session-level checks.

## Clean merged worktrees

`a agent clean` finds worktrees whose branches have merged or whose pull requests have closed. It keeps dirty worktrees and worktrees with active sessions by default. Preview candidates before cleanup:

```sh
a agent clean --dry-run
a agent clean
```

Use `--all` to scan repositories under the configured worktree repository root. The preview does not run the process check described below, so a listed candidate may still be skipped during cleanup. Cleanup asks for confirmation through terminal stdin unless `--yes` is passed; piped input is rejected. For exact flags, run `a agent clean --help`.

When cleanup removes a merged delegated worktree and a merge notification template is configured, armyknife sends the notification to its delegator. Notification failures do not prevent deletion; see [delegation](delegation.md) for notification configuration. Deletion runs `pre-worktree-delete` before removal and starts `post-worktree-delete` after successful removal; see [the deletion hook contracts](../hooks.md#pre-worktree-delete) and [post-delete hook](../hooks.md#post-worktree-delete).

## Deletion safety checks

Without `--force`, deletion stops if process inspection is unavailable or if it finds a non-shell process whose current working directory is inside the worktree. `lsof` supplies process working directories and the process table (libproc on macOS, `ps` elsewhere) supplies process ancestry and command details; if either inspection fails, armyknife keeps the worktree. Shell-only panes do not block deletion and are closed with the worktree.

The check ignores descendants of a managed Codex app-server. It also ignores `sqlite3` only when it is a child of a shell and its arguments begin with `-batch -noheader`, the invocation used by zsh-histdb. Other `sqlite3` processes still block deletion.

Descendants of the caller's tmux pane are excluded only when every known process from the caller to that pane has a working directory outside the worktree and no caller ancestor has a known working directory inside it. Missing working-directory data above the pane does not prevent that exclusion. Unrelated processes and processes in other panes still block deletion.

After a successful non-forced deletion, armyknife sends SIGTERM to captured process groups for managed Codex descendants whose working directory was inside the worktree. It excludes groups shared with the app-server or caller. With `--force`, deletion proceeds despite active processes or failed inspection, and armyknife signals process groups it can identify; when inspection fails, it proceeds without signaling. The caller and its ancestors are never signaled, and a process that ignores SIGTERM may remain running.

`a agent close --help` and `a agent clean --help` describe the current safety-related flags. The process guard is implemented in `src/shared/cleanup/worktree.rs` and `src/infra/process/snapshot/worktree.rs`.
