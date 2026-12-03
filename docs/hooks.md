# Hooks

armyknife supports git-style hooks for command lifecycle events. Place executable scripts in `~/.config/armyknife/hooks/` (or `$XDG_CONFIG_HOME/armyknife/hooks/`).

A synchronous hook fails the calling command if it exits with a non-zero status, or if the file exists without execute permission. A hook that does not exist is silently skipped. `pre-worktree-delete`, `post-worktree-delete`, `web-ui-expose`, and `web-ui-unexpose` are best-effort exceptions.

> **Behavior change (post 0.1.160).** Earlier versions only printed a warning on hook failure and continued the calling command. Synchronous hooks (including `post-worktree-create` and `pre-session-start`) now abort the calling command on a non-zero exit or a non-executable file. Worktree deletion hooks are exceptions: `pre-worktree-delete` runs best-effort and `post-worktree-delete` runs detached, so neither blocks deletion.

## `web-ui-expose` and `web-ui-unexpose`

When watch-web starts, it opens a separate loopback relay for each registered local web interface and calls `web-ui-expose` with that relay URL and port. The URL keeps the registered interface's path and query. The relay forwards HTTP requests, streaming responses, and WebSocket connections to the registered local port. The hook may print an external URL to stdout; watch-web stores that URL for remote clients. A missing hook or empty output leaves the interface without an external URL, while the local relay remains available. A failed expose hook also leaves it without an external URL until a retry succeeds.

When a registration disappears or watch-web shuts down, watch-web calls `web-ui-unexpose` with the relay URL and port plus the URL returned by `web-ui-expose`, if any, then closes the relay. watch-web also records successful exposures and unexposes registrations left by a previous process when it starts or synchronizes. Failed expose and unexpose attempts are retried with exponential backoff, starting after 2 seconds and capped at 10 minutes. Each retry occurs during a synchronization after its delay expires. Failed unexpose attempts remain recorded. If the port is already assigned to an active relay, watch-web discards the stale record without calling the hook, which acts on the port and could remove the active relay's exposure. Hooks time out after 30 seconds. Failures are logged and do not interrupt cleanup. Adding or removing a registration only updates the session record; hook execution follows when watch-web observes that change.

| Variable                       | Description                                        |
| ------------------------------ | -------------------------------------------------- |
| `ARMYKNIFE_WEB_UI_URL`         | Loopback relay URL, with the registered path/query |
| `ARMYKNIFE_WEB_UI_PORT`        | Port assigned to that relay                        |
| `ARMYKNIFE_WEB_UI_EXPOSED_URL` | URL returned by `web-ui-expose`; set for unexpose  |

Example `web-ui-expose` hook:

```sh
#!/bin/sh
printf 'https://review.example.invalid/%s\n' "$ARMYKNIFE_WEB_UI_PORT"
```

The hook decides how to expose or remove an interface. Each registration has its own relay port, and that port selects its upstream interface. Remote Crit URLs keep their registered URL and do not use these hooks.

## `post-worktree-create`

Runs after `a agent new --worktree` creates a worktree. It does not run when the command reuses an existing linked worktree. If the hook exits non-zero, `a agent new --worktree` removes the worktree it just created and rewinds the associated branch before propagating the error:

- A branch newly created in this invocation is deleted.
- A branch that pre-existed and was only checked out is left alone.
- A branch that `--force` rewrote is restored to its previous tip.

If the worktree cannot be removed automatically, the branch is left intact and `a agent new --worktree` points the user at `a agent close <worktree>` for manual cleanup.

Worktree creation hooks run under a per-repository lock because they may update shared Git config. Other `a agent new --worktree` calls for that repository wait until the hooks or their rollback finish. A waiting call prints a message. Do not invoke `a agent new --worktree` for the same repository from these hooks; the nested call would wait for the outer call to release the lock.

| Variable                  | Description                           |
| ------------------------- | ------------------------------------- |
| `ARMYKNIFE_WORKTREE_PATH` | Absolute path to the created worktree |
| `ARMYKNIFE_BRANCH_NAME`   | Branch name of the worktree           |
| `ARMYKNIFE_REPO_ROOT`     | Root path of the parent repository    |

## `pre-session-start`

Runs immediately before `a agent new` starts the selected engine, with or without `--worktree`. When a worktree is created, `post-worktree-create` runs first. When an existing linked worktree is reused, only `pre-session-start` runs. A non-zero exit or a non-executable hook aborts startup; a newly created worktree is removed and its branch is rolled back, while a reused worktree and branch are kept intact.

With `--worktree`, this hook runs under the per-repository worktree creation lock. Other `a agent new --worktree` calls for the same repository wait until the hooks or their rollback finish; invoking one from this hook would wait for the outer call to release the lock. Without `--worktree`, no worktree creation lock is held.

Pass `--skip-hooks` to `a agent new` to skip both `post-worktree-create` and `pre-session-start`. The flag also works without `--worktree`.

| Variable                | Description                                            |
| ----------------------- | ------------------------------------------------------ |
| `ARMYKNIFE_SESSION_CWD` | Absolute path to the directory where the engine starts |

Example: auto-trust a session directory for Claude Code.

```sh
#!/bin/sh
# ~/.config/armyknife/hooks/pre-session-start
jq --arg path "$ARMYKNIFE_SESSION_CWD" \
  '.projects[$path].hasTrustDialogAccepted = true' \
  ~/.claude.json | sponge ~/.claude.json
```

## `pre-worktree-delete`

Runs before `a agent close` removes the worktree directory. Unlike other hooks, failures here are best-effort: a non-zero exit or a non-executable hook only logs a warning to stderr, and the worktree is deleted anyway. Closing a worktree is something the user explicitly asked for, so a broken cleanup hook should not block it.

Use this to clean up processes tied to the worktree's lifecycle (e.g. a daemon started by a `post-worktree-create` hook) before the directory disappears out from under them.

| Variable                  | Description                                                         |
| ------------------------- | ------------------------------------------------------------------- |
| `ARMYKNIFE_WORKTREE_PATH` | Absolute path to the worktree being deleted                         |
| `ARMYKNIFE_BRANCH_NAME`   | Branch name of the worktree (empty string if it cannot be resolved) |
| `ARMYKNIFE_REPO_ROOT`     | Root path of the parent repository                                  |

Pass `--skip-hooks` to `a agent close` to skip this hook entirely.

Example: stop any process invoked against this worktree's path (e.g. a review-tool daemon started by a `post-worktree-create` hook).

```sh
#!/bin/sh
# ~/.config/armyknife/hooks/pre-worktree-delete
pkill -f "$ARMYKNIFE_WORKTREE_PATH" || true
```

## `post-worktree-delete`

Starts after a worktree has been removed successfully by `a agent close`, `a agent clean`, or the clean view in `a agent watch`. armyknife starts the hook in a detached session before it cleans up tmux panes, then continues without waiting for the hook to finish. A hook failure or a failure to start it does not undo deletion; startup failures are logged as warnings. The hook's working directory is the parent repository root.

This hook lets repository-specific scripts perform follow-up work after deletion. The built-in base-conflict notification was removed; add any replacement behavior to this hook. For example, gate repository-specific follow-up work on the merge status:

```sh
#!/bin/sh
if [ "$ARMYKNIFE_MERGED" != "true" ]; then
  exit 0
fi

cd "$ARMYKNIFE_REPO_ROOT"
# Run repository-specific follow-up work here.
```

When a command deletes multiple worktrees, armyknife starts one hook for each successful deletion while the remaining deletions may still be running. Scripts that scan repository-wide state should handle concurrent runs. Because the hook is detached, its stdout, stderr, and exit status are not returned to the calling command; startup warnings are written to armyknife's tracing log.

| Variable                  | Description                                                         |
| ------------------------- | ------------------------------------------------------------------- |
| `ARMYKNIFE_WORKTREE_PATH` | Absolute path of the deleted worktree                               |
| `ARMYKNIFE_BRANCH_NAME`   | Branch name of the worktree (empty string if it cannot be resolved) |
| `ARMYKNIFE_REPO_ROOT`     | Root path of the parent repository                                  |
| `ARMYKNIFE_MERGED`        | `true` if the branch was merged; otherwise `false`                  |

Pass `--skip-hooks` to `a agent close` to skip both worktree deletion hooks.

## `pre-pr-review` and `pre-pr-submit`

Both hooks share the same environment-variable contract and let user scripts lint the draft PR title and body. They differ only in when they fire:

- `pre-pr-review` runs right before `a ai pr-draft review` opens the editor. A non-zero exit aborts the review, surfacing violations early so they can be fixed in the same editor session before `submit`.
- `pre-pr-submit` runs right before `a ai pr-draft submit` creates or updates a PR on GitHub. A non-zero exit aborts submission and acts as the final gate.

| Variable                 | Description                                                                      |
| ------------------------ | -------------------------------------------------------------------------------- |
| `ARMYKNIFE_PR_TITLE`     | Draft PR title                                                                   |
| `ARMYKNIFE_PR_BODY_FILE` | Path to a temp file containing the draft PR body (removed when the hook returns) |
| `ARMYKNIFE_PR_OWNER`     | Target repository owner                                                          |
| `ARMYKNIFE_PR_REPO`      | Target repository name                                                           |
| `ARMYKNIFE_PR_HEAD`      | Head branch the PR is created from                                               |
| `ARMYKNIFE_PR_BASE`      | Base branch (`--base`); empty string at review time or when defaulted by GitHub  |
| `ARMYKNIFE_PR_NUMBER`    | Existing PR number when updating; empty string at review time or when creating   |
| `ARMYKNIFE_PR_IS_UPDATE` | `1` when updating an existing open PR, `0` at review time or when creating       |

Example: forbid links to issues or PRs in other organizations. Symlinking the same script to both hook names enforces the rule at review time and again at submit time.

```sh
#!/bin/sh
# ~/.config/armyknife/hooks/pre-pr-review (symlink the same file to pre-pr-submit)
# Match any github.com link to an issue/PR, then filter out the allow-listed owner.
if grep -oE 'https?://github\.com/[^/]+/[^/]+/(issues|pull)/[0-9]+' \
    "$ARMYKNIFE_PR_BODY_FILE" \
    | grep -vE '^https?://github\.com/fohte/'; then
  echo "cross-org issue/PR links are not allowed" >&2
  exit 1
fi
```

## `pre-pr-merge`

Runs after armyknife confirms the pull request is open and has no merge conflicts, and before it waits for required checks. After checks pass, armyknife confirms that the head SHA is unchanged and passes that SHA to GitHub's merge command. A non-zero exit aborts the merge.

| Variable                | Description                                    |
| ----------------------- | ---------------------------------------------- |
| `ARMYKNIFE_PR_NUMBER`   | Pull request number                            |
| `ARMYKNIFE_PR_OWNER`    | Target repository owner                        |
| `ARMYKNIFE_PR_REPO`     | Target repository name                         |
| `ARMYKNIFE_PR_URL`      | Pull request URL                               |
| `ARMYKNIFE_PR_HEAD_SHA` | Head commit SHA confirmed before the hook runs |

## `post-pr-merge`

Runs at the end of a successful `a gh pr-merge` command, after the head worktree is closed and any linked tq task is reported. It runs only when this command confirms the merge; it does not run for an already-merged or enqueued pull request, or for merges started from watch-web. A missing hook is ignored. A hook failure prints a warning and does not change the merge result or exit code.

| Variable                | Description                                    |
| ----------------------- | ---------------------------------------------- |
| `ARMYKNIFE_PR_NUMBER`   | Pull request number                            |
| `ARMYKNIFE_PR_OWNER`    | Target repository owner                        |
| `ARMYKNIFE_PR_REPO`     | Target repository name                         |
| `ARMYKNIFE_PR_URL`      | Pull request URL                               |
| `ARMYKNIFE_PR_HEAD_SHA` | Head commit SHA confirmed before the hook runs |
