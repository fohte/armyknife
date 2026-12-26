# Agent sweep

`a agent sweep` reconciles session state and cleans up work that no longer needs an active session. It runs as a [resident process](#resident-process) that acts as sessions change, or as a one-shot pass.

```sh
a agent sweep --dry-run
a agent sweep install
a agent sweep status
```

Use `a agent sweep --help` for the available commands and flags. A one-shot run can be invoked directly; `install`, `uninstall`, and `status` manage the macOS LaunchAgent that keeps the resident process running.

## What a sweep does

- **Remove empty background task directories.** Empty session directories are removed after their last marker is cleared and during sweep; directories containing any file are left in place. Dry-run reports how many empty directories it would remove.
- **Recover sessions whose process died.** A process killed with `SIGKILL`, for example under memory pressure, runs no hook, so `a agent peer notify` cannot resume its session. Before retrying notifications, sweep records such a `Running`, `WaitingInput`, `Stopped`, or `Failed` session with a tmux pane as `Paused` and drops its pending tasks and permission requests. It leaves a session alone while the record is less than a minute old or it cannot confirm that no process runs it, for example while the tmux server is down. This pass runs even when auto-pause is disabled. Codex turns are reconciled before it, so a session that reconciliation marks `Failed` or `Stopped` is recorded as `Paused` on a later run. A dead Codex session with a tmux pane is usually paused before it is old enough for reconciliation to mark it `Ended`.
- **Pause idle sessions.** A session must be `Stopped` for the configured timeout. Pending background work and recent unsent composer edits protect it from being treated as idle. Sweep does not signal a process with an active Claude Code Remote Control connection, or of a session with a [server in use](#servers-in-use). On the first shutdown request for Codex, sweep tries Ctrl+D only when the process is a descendant of its recorded tmux pane, then falls back to SIGTERM if it remains alive; otherwise it sends SIGTERM directly. Claude Code receives SIGTERM directly. A shutdown request alone does not confirm exit, so the session remains `Stopped` until its process is gone; it is then marked `Paused` and can be resumed later. See [session tracking](session-tracking.md) for session states and [sessions](sessions.md) for resuming.
- **Reap lingering processes for paused sessions.** Sweep matches live Claude and Codex processes to `Paused` records by their resume arguments, and checks Claude's process registry when no resume argument is available. This works when the record has no tmux pane. It gives a resume hook one sweep interval to update the record before signaling matching processes. Pending work, a recent unsent draft or notification, an active or unreadable Remote Control connection, or an unavailable PID start identity prevents signaling. Sweep rechecks each process identity before signaling.
- **End processes left by paused sessions.** On macOS, sweep sends SIGTERM to the processes that a `Paused` session started and that still run, such as a server that detached from it. Those that others use are kept. See [leftover processes](#leftover-processes).
- **Reconcile Codex turns.** Sweep checks running Codex sessions against the app server and updates sessions whose latest turn failed or was interrupted. An old session with no live pane and an unloaded thread is marked `Ended` only when the app server confirms that its rollout is missing. A pane on a stopped tmux server counts as unknown, not missing, so it does not lead to `Ended`. A failed app-server check leaves the session unchanged for that pass; dead-session recovery can still pause it, and its failed turn then goes unreported.
- **Close unused panes.** tmux panes left with an idle shell are closed. See [unused panes](#unused-panes).
- **Close completed worktrees.** An idle `Stopped` or `Paused` session with a linked worktree is closed through the regular close path after its pull request is merged. Pending background work, a configured `waiting` status set after the merge, or registered [wait targets](status-and-requests.md#wait-targets) prevent automatic close. The normal close cleanup runs and the delegating session is notified. A successful close sends a desktop notification with the pull request number and title.
- **Resume sessions whose wait is over.** A `Stopped` or `Paused` session gets a message once its [wait targets](status-and-requests.md#wait-targets) settle, which the notification retry below delivers.
- **Retry undelivered notifications.** Recent undelivered messages, such as background-task completions and wait results, are retried for sessions that can still receive them. Sweep also sends a delayed unreported-stop notification to a parent when a delegated session remains stopped and the corresponding notification template is configured, after [a delay that depends on what the session stopped on](delegation.md#unreported-stop-timing).
- **Remove stale registrations and temporary directories.** Unreachable local Crit and web UI links are cleared while live Crit daemons are retained. Review markers left by a killed review are removed from every session, including ended and archived ones, once neither the process that recorded the marker nor the document's review lock is alive; markers without a document path are kept. Temporary `agent-<session-id>` directories for ended sessions are removed; directories without a session record are removed only after they are old. An empty or unreadable session store leaves these directories untouched.

## Unused panes

A sweep closes the panes that hold only an idle shell, which returns their ptys. A window or tmux session left without panes goes with them. A pane is closed only when all of these hold:

- it is on the default tmux server (`tmux -L default`) and its process is running
- its terminal holds only its shell and the history `sqlite3` that the shell started
- no session other than an `Ended` one or one whose conversation is gone is recorded with its pane ID, whichever server the record names, including archived sessions and sessions replaced by a rewind
- its session option names no session, an `Ended` one, one whose conversation is gone, or one recorded in another existing pane of the server whose option names it too
- the later of its terminal's last input and its shell's start is at least 24 hours old
- no client shows its window

The conversation of a Claude session, which Claude Code [deletes when left unused](https://code.claude.com/docs/en/settings-reference#cleanupperioddays), is gone when its file is neither at the recorded transcript path nor in any directory under `projects/` of the Claude configuration directory (`CLAUDE_CONFIG_DIR` of the sweep process, or `~/.claude`). This applies to a `Paused` record, and to a Claude session ID with no record. A conversation counts as still there when this cannot be checked.

So the pane of a paused session is kept while its conversation may exist, as is one whose option names a Codex session with no record. Nothing is closed when a session record or the pane list cannot be read. The last input, processes, shell, and viewers are checked again right before a pane is closed.

The [resident process](#resident-process) checks at start and then every hour; a one-shot run checks once. `--dry-run` prints each pane's position and kind, `no_session`, `ended_session`, `resumed_elsewhere`, or `conversation_gone`, instead of closing it. Each closed pane is logged as `agent.sweep.unused_pane_closed` with its position, kind, and session ID if it has one.

## Servers in use

An idle session is not paused while a TCP server it started has an established connection from outside the session. Sweep checks this when the pause is due and the agent process is alive. While a server is in use, it looks again after the idle timeout, or after five minutes if the timeout is shorter. Sweep lists connections with `lsof`; when it cannot list the processes or connections, it does not pause, and tries again in five minutes.

The session's processes are its agent process, those found through the [environment variables](#leftover-processes), and the descendants of both, except armyknife and what it runs (an agent it started, and what runs under that, still count), Crit daemons serving the session's links, the Codex app server itself, and the processes of another session. MCP servers that run under the Codex app server are not counted, as the server is shared.

A server is not seen as in use:

- while no connection is open, for example between the requests of a browser that has its page open
- when its process does not run under the agent process, and neither it nor an ancestor has a readable environment naming the session

## Leftover processes

Once a session has been `Paused` and its record unchanged for a minute, sweep asks what it left running to end: the processes found through their environment variables, and all of their descendants. It sends SIGTERM to parents before their children, never SIGKILL. A session with a [server in use](#servers-in-use) keeps every process. These are kept too, along with their ancestors and descendants:

- tmux, armyknife and Crit, including the Crit daemons serving the session's links, so the pane's shell and an editor that armyknife opened for a review stay
- the processes of another known session
- Claude Code, and Codex other than its shared app server. The app server stays itself, but the commands it ran for the session do not
- processes with a Unix socket that something outside the session is connected to, such as an MCP server that sessions share
- processes running in `/` or in the home directory, such as system-wide daemons

A process whose working directory cannot be read is not signaled either.

The variables are `CODEX_SESSION_ID`, `CLAUDE_CODE_SESSION_ID`, and `ARMYKNIFE_SESSION_ID` in the environment a process was started with. The process belongs to the first session in the store they name, in this order. When ending processes, a named session that is neither `Paused` nor `Ended` comes first, as an agent started within another session inherits the outer variables. Sweep takes no other variable from it.

A session kept for a connection is looked at again after the idle timeout, at least a minute, and one whose processes or connections could not be listed after five minutes. Both apply to the resident process, which asks each process once; a one-shot run looks once, and it or a restarted resident process asks again. Dry-run prints the processes instead of signaling them. A command ends before the first word that looks like a variable assignment, and values of options and headers whose names suggest a credential are redacted; other secrets in the arguments, such as a password in a URL, are printed.

Limits:

- A long job detached with, for example, `nohup` is ended unless one of the rules above keeps it, and can lose its progress.
- A process that ignores SIGTERM keeps running.
- A process is not found when neither it nor an ancestor has a readable environment naming the session. Environments of other users' processes cannot be read, nor, on macOS with SIP, those of restricted ones, which OS binaries such as `/bin/zsh` or `/bin/sleep` are expected to be. A process started with a cleared environment has none, and one that rewrote its title to one longer than its arguments (on macOS, also a few bytes shorter) overwrites or hides it.
- Nothing is ended on other operating systems.

## Scheduling and configuration

On macOS, `a agent sweep install` installs a per-user LaunchAgent that keeps the [resident process](#resident-process) running from login onward, starting it again if it exits. It replaces a LaunchAgent installed earlier, including one that runs sweep on an interval.

The LaunchAgent starts the binary that ran `install` through a zsh login shell, as launchd passes little of the user's environment on. The resident process has the environment that the login startup files, such as `.zprofile`, set when it started; `.zshrc` is not read. Run `install` again to restart it after changing that environment, or after moving the binary.

`a agent sweep uninstall` removes the agent; `a agent sweep status` reports whether it is installed and bootstrapped, and the pid of the resident process. The plist is `~/Library/LaunchAgents/fohte.armyknife.cc-sweep.plist`. Launchd stderr goes to `cc/logs/sweep.log` under the armyknife cache (for a standard release build, `~/.cache/armyknife/cc/logs/sweep.log`); it falls back to `/tmp/armyknife-cc-sweep.log` if the cache path cannot be resolved. These service commands are not supported on other operating systems.

On other systems, keep `a agent sweep daemon` running with the platform's service manager.

Configure auto-pause under `agent.auto_pause`. For example, increase the idle window when stopped sessions should remain available longer:

```yaml
agent:
  auto_pause:
    timeout: 45m
```

Set `agent.auto_pause.enabled: false` to disable automatic shutdown of idle `Stopped` sessions. Paused-process reaping, ending [leftover processes](#leftover-processes), closing [unused panes](#unused-panes), dead-session recovery, Codex reconciliation, merged-pull-request cleanup, wait checks, notification retries, stale-registration cleanup, and the installed LaunchAgent remain in place. Passing `--timeout` overrides the configured timeout for that invocation and enables automatic shutdown of idle `Stopped` sessions for that run, even when the setting is disabled. See [config-schema.json](../config-schema.json) for the full setting descriptions and defaults.

## Resident process

`a agent sweep daemon` runs every pass once at startup, then stays running and wakes only when the session store changes, a deadline comes, a process a session depends on exits, or GitHub reports a change to a [pull request it follows](#pull-request-subscriptions). It runs each pass for the sessions such an event concerns. Session store changes are gathered for up to 5 seconds and handled together; the other events end that wait. A status change undone within that time goes unnoticed, so what it would have started waits for a later one. What no such event reports waits for a later one or a daemon restart, as noted below:

- **Auto-pause, Codex turn reconciliation, and unreported-stop notifications** run when their deadlines come. A process that ignores a shutdown request is asked again after five minutes.
- **Paused-process reaping** runs for live processes recorded as `Paused`, even when automatic shutdown of idle `Stopped` sessions is disabled.
- **Dead-session recovery** runs a minute after the session's process exits, which leaves time for its end to be recorded.
- **Merged-worktree close** runs at daemon start, when a session becomes `Stopped` or `Paused` with no background task, and when the open pull request of such a session changes on GitHub. A check that cannot reach GitHub is retried every five minutes, up to 12 times. The daemon then logs `agent.sweep.merged_check_given_up` and does not check the session again until it next becomes `Stopped` or `Paused`, the daemon restarts, or a subscription the session still waits on reports a change.
- **Wait checks** run at daemon start, when a session with wait targets stops, and when a pull request it waits on changes. Targets that remain unsettled are checked again every five minutes.
- **Notification retries** run at daemon start, when a message is saved for a retry, when a session's status changes, and when a background task's process exits. While a message saved in the previous 24 hours remains, they run again every five minutes.
- **Local link cleanup** runs five minutes after a link is added and when the Crit daemon serving one exits. Other web UI servers are not waited on, so their links are cleared only at those times or at daemon start.
- **Leftover processes** are ended a minute after a session becomes `Paused`, and at daemon start for every `Paused` session. Sessions kept for a connection, or that could not be checked, are looked at [again](#leftover-processes).
- **Review marker cleanup** runs when the processes holding a review exit.
- **Temporary directory cleanup** runs a minute after a session ends. The directory of a deleted record is removed once it is old; other directories without a record are removed only at daemon start.

The daemon can exit with an error while it starts. Once started, it logs a failure and tries again, and exits with an error only when it cannot restart as a replaced binary. The LaunchAgent starts it again whenever it exits. A deadline that passes while the machine sleeps may be acted on late.

Only one daemon runs at a time, and a second one waits for it to exit. The daemon takes turns with `a agent sweep run`. It reads the configuration once, at startup; run `a agent sweep install` again to restart an installed one after changing it. When `a update`, or anything else, replaces its binary, the daemon restarts as the new one between passes. It does not run the automatic update itself.

### Pull request subscriptions

For each open pull request that `Stopped` or `Paused` sessions wait on, their own branch's or a [wait target](status-and-requests.md#wait-targets), the daemon holds one [GitHub Event Streams](https://docs.github.com/en/integrations/how-tos/using-github-event-streams) subscription for state changes and submitted reviews. It checks those sessions again on each event and each time the stream connects, as events sent while disconnected are not replayed. A subscription expires after 24 hours; the daemon then checks the sessions and subscribes again if they still wait on the pull request. It deletes a subscription once no session waits on the pull request, for example after a session is closed or resumed, and deletes at startup those an earlier daemon left behind. A dry run subscribes to nothing.

Event Streams is in public preview: GitHub admits accounts from a waitlist and limits each to 100 subscriptions. When it refuses a subscription or its stream, the daemon logs `agent.sweep.pull_request_subscribe_failed` or `agent.sweep.pull_request_stream_failed` and tries again only at the next check of that session. Only wait targets fall back to periodic checks. A stream refused after it has connected is instead treated as an expired subscription. A subscription request still rate-limited after five retries counts as refused.

## Investigating a sweep

Use dry-run before applying cleanup, especially when checking a shorter timeout. Dry-run reports candidates without signaling processes, updating session records, closing sessions, saving or retrying messages, or deleting temporary directories.

```sh
a agent sweep --timeout 1s --dry-run
```

Set `$LOG` to today's release-build log path from the log-path section in [logging](../logging.md); use the development log directory for development builds:

```sh
LOG="$HOME/.cache/armyknife/logs/armyknife.log.$(date +%F)"
jq -c 'select(.session == "sample-session")' "$LOG"
```

If a session remains `Stopped`, compare its last activity with the configured timeout and check whether background work or a composer draft is still pending. `agent.sweep.server_in_use` means a [server in use](#servers-in-use) holds the pause, and `agent.sweep.server_check_failed` that the check for one failed. A signal request alone does not mean the process exited; later passes check it again. For dry-run results, `agent.sweep.dry_run_pause_dead_session` means the process is gone and the session would be recorded as `Paused`; `agent.sweep.dry_run_pause` means no live PID was found and the session would be confirmed `Paused`; `agent.sweep.dry_run_signal` means a live PID was found and would receive a shutdown request; `agent.sweep.dry_run_paused_process_wait_for_hook` means sweep would wait for a resume hook; `agent.sweep.dry_run_paused_process_signal` means sweep would signal a live process recorded as `Paused`; `agent.sweep.dry_run_leftover_process` means sweep would signal a [leftover process](#leftover-processes). `agent.sweep.dry_run_unused_pane` means sweep would close an [unused pane](#unused-panes). `agent.sweep.leftover_processes_in_use` and `agent.sweep.leftover_processes_connected` mean a connection keeps leftover processes. If an expected Codex update or merged-worktree close is missing, inspect that session's log records for the failed lookup or skipped pass before changing its status manually.

Implementation: [sweep command](../../src/commands/agent/sweep/mod.rs), [resident process](../../src/commands/agent/sweep/daemon.rs), [pull request subscriptions](../../src/commands/agent/sweep/daemon/subscriptions.rs), [dead-session recovery](../../src/commands/agent/sweep/dead_sessions.rs), [leftover processes](../../src/commands/agent/sweep/leftover_processes.rs), [unused panes](../../src/commands/agent/sweep/unused_panes.rs), [Codex turn reconciliation](../../src/commands/agent/sweep/codex_turn_status.rs), [merged-worktree cleanup](../../src/commands/agent/sweep/merged_close.rs), and [wait checks](../../src/commands/agent/sweep/settled_waits.rs).
