# Agent sweep

`a agent sweep` periodically reconciles session state and cleans up work that no longer needs an active session. Run it repeatedly so sessions that become idle between invocations are handled later.

```sh
a agent sweep --dry-run
a agent sweep install
a agent sweep status
```

Use `a agent sweep --help` for the available commands and flags. A one-shot run can be invoked directly; `install`, `uninstall`, and `status` manage the periodic macOS LaunchAgent. `daemon` runs sweep as a [resident process](#resident-process) instead.

## What a sweep does

- **Recover sessions whose process died.** A process killed with `SIGKILL`, for example under memory pressure, runs no hook, so `a agent peer notify` cannot resume its session. Before retrying notifications, sweep records such a `Running`, `WaitingInput`, `Stopped`, or `Failed` session with a tmux pane as `Paused` and drops its pending tasks and permission requests. It leaves a session alone while the record is less than a minute old or it cannot confirm that no process runs it, for example while the tmux server is down. This pass runs even when auto-pause is disabled. Codex turns are reconciled before it, so a session that reconciliation marks `Failed` or `Stopped` is recorded as `Paused` on a later run. A dead Codex session with a tmux pane is usually paused before it is old enough for reconciliation to mark it `Ended`.
- **Pause idle sessions.** A session must be `Stopped` for the configured timeout. Pending background work and recent unsent composer edits protect it from being treated as idle. Without a tmux pane, sweep matches Claude and Codex processes by their resume arguments and leaves the record `Stopped` when identity is unresolved. With a Claude pane, the pane session option and live per-process registry must agree. An active or unreadable Claude Code Remote Control connection prevents signaling. On the first shutdown request for Codex, sweep tries Ctrl+D only when the process is a descendant of its recorded tmux pane, then falls back to SIGTERM if it remains alive; otherwise it sends SIGTERM directly. Claude Code receives SIGTERM directly. A shutdown request alone does not confirm exit, so the session remains `Stopped` until its process is gone; it is then marked `Paused` and can be resumed later. See [session tracking](session-tracking.md) for session states and [sessions](sessions.md) for resuming.
- **Reap lingering processes for paused sessions.** Sweep checks every live, non-forked process whose resume arguments identify a `Paused` session. The first pass waits one sweep interval for a resume hook to update the record; later passes signal the process only while the record remains `Paused` and cleanup is eligible.
- **Reconcile Codex turns.** Sweep checks running Codex sessions against the app server and updates sessions whose latest turn failed or was interrupted. An old session with no live pane and an unloaded thread is marked `Ended` only when the app server confirms that its rollout is missing. A pane on a stopped tmux server counts as unknown, not missing, so it does not lead to `Ended`. A failed app-server check leaves the session unchanged for that pass; dead-session recovery can still pause it, and its failed turn then goes unreported.
- **Close completed worktrees.** An idle `Stopped` or `Paused` session with a linked worktree is closed through the regular close path after its pull request is merged. Pending background work or a configured `waiting` status set after the merge prevents automatic close. The normal close cleanup runs and the delegating session is notified. A successful close sends a desktop notification with the pull request number and title.
- **Retry undelivered notifications.** Recent background-task completion messages are retried for sessions that can still receive them. Sweep also sends a delayed unreported-stop notification to a parent when a delegated session remains stopped and the corresponding notification template is configured.
- **Remove stale registrations and temporary directories.** Unreachable local Crit and web UI links are cleared while live Crit daemons are retained. Review markers left by a killed review are removed from every session, including ended and archived ones, once neither the process that recorded the marker nor the document's review lock is alive; markers without a document path are kept. Temporary `agent-<session-id>` directories for ended sessions are removed; directories without a session record are removed only after they are old. An empty or unreadable session store leaves these directories untouched.

## Scheduling and configuration

On macOS, `a agent sweep install` installs a per-user LaunchAgent that runs sweep at login and every five minutes afterward. It invokes `a agent sweep run` through `/bin/zsh -lc` so the user's login `PATH` exposes `a` and `tmux`, including Homebrew installations. An eligible session may therefore wait up to five minutes past its configured idle timeout for the next pass; if its process stays alive after a shutdown request, it remains `Stopped` until a later pass confirms exit. The LaunchAgent stays installed when auto-pause is disabled in config; that setting disables only the auto-pause pass. `a agent sweep uninstall` removes the agent; `a agent sweep status` reports whether it is installed and bootstrapped. The plist is `~/Library/LaunchAgents/fohte.armyknife.cc-sweep.plist`. Launchd stderr goes to `cc/logs/sweep.log` under the armyknife cache (for a standard release build, `~/.cache/armyknife/cc/logs/sweep.log`); it falls back to `/tmp/armyknife-cc-sweep.log` if the cache path cannot be resolved. These service commands are not supported on other operating systems.

On other systems, schedule `a agent sweep run` with the platform's job scheduler.

Configure auto-pause under `agent.auto_pause`. For example, increase the idle window when stopped sessions should remain available longer:

```yaml
agent:
  auto_pause:
    timeout: 45m
```

Set `agent.auto_pause.enabled: false` to disable automatic shutdown of idle `Stopped` sessions. Sweep still recovers dead sessions and reaps live processes whose records are `Paused`, along with Codex reconciliation, merged-pull-request cleanup, notification retries, stale-registration cleanup, and the installed LaunchAgent. Passing `--timeout` overrides the configured timeout for that invocation and enables auto-pause for that run, even when the setting is disabled. See [config-schema.json](../config-schema.json) for the full setting descriptions and defaults.

## Resident process

`a agent sweep daemon` runs every pass once at startup, then stays running and wakes only when the session store changes, a deadline comes, or a process a session waits on exits (one asked to shut down, or one that still holds background tasks). From then on it handles auto-pause, Codex turn reconciliation, and delayed unreported-stop notifications for the sessions concerned. The other passes run only at startup, so keep `a agent sweep run` scheduled for them. A process that ignores a shutdown request is asked again after five minutes. Once started, the daemon logs a failure and tries again instead of exiting. A deadline that passes while the machine sleeps may be acted on late.

Only one daemon can run at a time, and it takes turns with `a agent sweep run`. It reads the configuration once, at startup. `install` does not set it up: the LaunchAgent runs `sweep run`.

## Investigating a sweep

Use dry-run before applying cleanup, especially when checking a shorter timeout. Dry-run reports candidates without signaling processes, updating session records, closing sessions, retrying deliveries, or deleting temporary directories.

```sh
a agent sweep --timeout 1s --dry-run
```

Set `$LOG` to today's release-build log path from the log-path section in [logging](../logging.md); use the development log directory for development builds:

```sh
LOG="$HOME/.cache/armyknife/logs/armyknife.log.$(date +%F)"
jq -c 'select(.session == "sample-session")' "$LOG"
```

If a session remains `Stopped`, compare its last activity with the configured timeout and check whether background work or a composer draft is still pending. A signal request alone does not mean the process exited; later sweep runs continue checking it. For a live `Paused` process without `sweep_signaled`, sweep sets the flag and waits one run for a resume hook to update the status. If the record remains `Paused`, sweep sends SIGTERM on the next run and repeats while the process stays alive. Active or unreadable Remote Control state and an unsent composer draft keep a process alive. For dry-run results, `agent.sweep.dry_run_pause_dead_session` means the process is gone and the session would be recorded as `Paused`; `agent.sweep.dry_run_pause` means no live PID was found and the session would be confirmed `Paused`; `agent.sweep.dry_run_signal` means a live PID was found and would receive a shutdown request; `agent.sweep.dry_run_paused_process_wait_for_hook` means sweep would wait for the resume hook; `agent.sweep.dry_run_paused_process_signal` means sweep would signal the live Paused process. If an expected Codex update or merged-worktree close is missing, inspect that session's log records for the failed lookup or skipped pass before changing its status manually.

Paused-process cleanup uses the Paused status as the idle signal. Sweep rechecks the PID start token immediately before signaling so a reused PID is not targeted.

Implementation: [sweep command](../../src/commands/agent/sweep/mod.rs), [resident process](../../src/commands/agent/sweep/daemon.rs), [dead-session recovery](../../src/commands/agent/sweep/dead_sessions.rs), [Codex turn reconciliation](../../src/commands/agent/sweep/codex_turn_status.rs), and [merged-worktree cleanup](../../src/commands/agent/sweep/merged_close.rs).
