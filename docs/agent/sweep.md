# Agent sweep

`a agent sweep` periodically reconciles session state and cleans up work that no longer needs an active session. Run it repeatedly so sessions that become idle between invocations are handled later.

```sh
a agent sweep --dry-run
a agent sweep install
a agent sweep status
```

Use `a agent sweep --help` for the available commands and flags. A one-shot run can be invoked directly; `install`, `uninstall`, and `status` manage the periodic macOS LaunchAgent.

## What a sweep does

- **Pause idle sessions.** A session must be `Stopped` for the configured timeout. Pending background work and recent unsent composer edits protect it from being treated as idle. Sweep does not signal a process with an active Claude Code Remote Control connection. A shutdown request alone does not confirm exit, so the session remains `Stopped` until its process is gone; it is then marked `Paused` and can be resumed later. Sweep also checks whether a live process matches a `Paused` session that was resumed manually, and waits for that process to be idle before stopping it. See [session tracking](session-tracking.md) for session states and [sessions](sessions.md) for resuming.
- **Reconcile Codex turns.** Sweep checks running Codex sessions against the app server and updates sessions whose latest turn failed or was interrupted. An old session with no live pane and an unloaded thread is marked `Ended` only when the app server confirms that its rollout is missing. A failed app-server check leaves the session unchanged for that pass.
- **Close completed worktrees.** An idle `Stopped` or `Paused` session with a linked worktree is closed through the regular close path after its pull request is merged. Pending background work or a configured `waiting` status set after the merge prevents automatic close. The normal close cleanup runs and the delegating session is notified.
- **Retry undelivered notifications.** Recent background-task completion messages are retried for sessions that can still receive them. Sweep also sends a delayed unreported-stop notification to a parent when a delegated session remains stopped and the corresponding notification template is configured.
- **Remove stale registrations and temporary directories.** Unreachable local Crit and web UI links are cleared while live Crit daemons are retained. Temporary `agent-<session-id>` directories for ended sessions are removed; directories without a session record are removed only after they are old. An empty or unreadable session store leaves these directories untouched.

## Scheduling and configuration

On macOS, `a agent sweep install` installs a per-user LaunchAgent that runs sweep at login and periodically afterward. It invokes armyknife through a login shell so the user's normal command path is available. `a agent sweep uninstall` removes that agent; `a agent sweep status` reports whether it is installed and bootstrapped. These service commands are not supported on other operating systems.

On other systems, schedule `a agent sweep run` with the platform's job scheduler. Sweep is a one-shot command; it does not keep its own scheduler running.

Configure auto-pause under `agent.auto_pause`. For example, increase the idle window when stopped sessions should remain available longer:

```yaml
agent:
  auto_pause:
    timeout: 45m
```

Set `agent.auto_pause.enabled: false` to disable only the auto-pause pass. Codex reconciliation, merged-pull-request cleanup, notification retries, and stale-link cleanup still run. Passing `--timeout` overrides the configured timeout for that invocation and enables auto-pause for that run, even when the setting is disabled. See [config-schema.json](../config-schema.json) for the full setting descriptions and defaults.

## Investigating a sweep

Use dry-run before applying cleanup, especially when checking a shorter timeout. Dry-run reports candidates without signaling processes, updating session records, closing sessions, retrying deliveries, or deleting temporary directories.

```sh
a agent sweep --timeout 1s --dry-run
```

For a specific session, follow the log location and JSONL guidance in [logging](../logging.md), then filter its records:

```sh
jq -c 'select(.session == "sample-session")' "$LOG"
```

If a session remains `Stopped`, compare its last activity with the configured timeout and check whether background work or a composer draft is still pending. A signal request alone does not mean the process exited; later sweep runs continue checking it. If an expected Codex update or merged-worktree close is missing, inspect that session's log records for the failed lookup or skipped pass before changing its status manually.

Implementation: [sweep command](../../src/commands/agent/sweep/mod.rs), [Codex turn reconciliation](../../src/commands/agent/sweep/codex_turn_status.rs), and [merged-worktree cleanup](../../src/commands/agent/sweep/merged_close.rs).
