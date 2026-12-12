# Logging

Structured JSONL logs for debugging armyknife internals — primarily the
`agent auto-compact` and `agent sweep` workflows that misbehave silently when they
fail.

## Where logs go

```
~/.cache/armyknife/logs/armyknife.log.YYYY-MM-DD (release builds)
~/.cache/armyknife-dev/logs/armyknife.log.YYYY-MM-DD (development builds)
```

- Daily rotation; the latest 7 files are retained, older files are removed
  by `tracing-appender` itself
- Format: one JSON object per line (JSONL)
- Init failures (no home dir, unwritable cache, etc.) are silently swallowed
  so that a CLI binary never dies because its log can't be opened

## Controlling the level

`ARMYKNIFE_LOG` accepts:

| value   | effect                     |
| ------- | -------------------------- |
| `off`   | No logs are written        |
| `error` | Only warnings/errors       |
| `info`  | Lifecycle events (default) |
| `debug` | Adds verbose internals     |

The variable also accepts `tracing-subscriber` directives like
`armyknife=debug,info` for module-level overrides.

## Anatomy of a log line

```json
{
  "timestamp": "2026-05-06T09:12:26.303328Z",
  "level": "INFO",
  "event": "agent.sweep.start",
  "timeout": "30m",
  "dry_run": true,
  "target": "a::commands::agent::sweep",
  "span": { "run_id": "6ac23df6", "name": "agent.sweep" }
}
```

Top-level fields:

- `timestamp` — UTC, RFC 3339
- `level` — `INFO` / `WARN` / `ERROR`
- `event` — fully-qualified `<area>.<verb>` (e.g. `agent.auto_compact.schedule.armed`),
  the primary key for filtering
- `target` — Rust module path the event was emitted from
- `span.run_id` — short hex id that groups every event from a single
  invocation (one sweep pass, one schedule worker, one hook call)
- `span.name` — area identifier matching the `event` prefix
  (`agent.sweep` / `agent.auto_compact.schedule` / `agent.hook`)

Other fields are event-specific. `session` is present whenever an event
relates to one agent session.

## Querying with jq

```bash
LOG=~/.cache/armyknife/logs/armyknife.log.$(date +%F)

# All events from one sweep run
jq -c 'select(.span.run_id == "6ac23df6")' "$LOG"

# Lifecycle of a specific agent session
jq -c 'select(.session == "ec2143e0-…")' "$LOG"

# Decision distribution across schedule workers
jq -r 'select(.event == "agent.auto_compact.schedule.decision") | .decision' "$LOG" \
  | sort | uniq -c

# Everything from the auto-compact subsystem
jq -c 'select(.event | startswith("agent.auto_compact"))' "$LOG"

# Tail and pretty-print live
tail -F "$LOG" | jq -c .
```

## Event reference

### `agent auto-compact`

Stop hook (parent process):

| event                             | meaning                                                      |
| --------------------------------- | ------------------------------------------------------------ |
| `agent.auto_compact.spawn`        | Stop hook is forking a `schedule` worker                     |
| `agent.auto_compact.spawn_failed` | `current_exe` resolution or `spawn_detached` failed          |
| `agent.auto_compact.skipped`      | Spawn skipped (`reason=disabled` / `reason=bg_task_pending`) |

`schedule` worker (detached child):

| event                                              | meaning                                                                                                                   |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `agent.auto_compact.schedule.start`                | Worker entered its run loop                                                                                               |
| `agent.auto_compact.schedule.cancelled_prev`       | Sent SIGTERM to an earlier worker for the same pane; `already_gone=true` when the prior worker had already exited (ESRCH) |
| `agent.auto_compact.schedule.cancel_prev_failed`   | SIGTERM to a prior worker failed (non-ESRCH)                                                                              |
| `agent.auto_compact.schedule.armed`                | About to sleep `idle_timeout_secs`                                                                                        |
| `agent.auto_compact.schedule.exit`                 | Returned early; `reason` is `disabled` / `session_missing_at_arm` / `preempted` / `session_missing_at_wake`               |
| `agent.auto_compact.schedule.inputs`               | Snapshot of every input fed to `decide_compact` (status, branch_merged, context_tokens, …)                                |
| `agent.auto_compact.schedule.decision`             | Final `CompactDecision` value                                                                                             |
| `agent.auto_compact.schedule.compact_executed`     | SIGTERMed `claude` and spawned `claude -r -p /compact`                                                                    |
| `agent.auto_compact.schedule.sigterm_failed`       | SIGTERM to the live `claude` process failed (non-ESRCH)                                                                   |
| `agent.auto_compact.schedule.compact_spawn_failed` | `claude -r -p /compact` spawn failed                                                                                      |

### `agent sweep`

| event                                                 | meaning                                                                                                                                                                         |
| ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `agent.sweep.start`                                   | One sweep pass is starting (`timeout`, `dry_run`, `pause_enabled`)                                                                                                              |
| `agent.sweep.auto_pause_failed`                       | The auto-pause pass failed; the sweep continues to Codex status handling and merged-session close                                                                               |
| `agent.sweep.codex_status_failed`                     | The Codex status pass failed; merged-session close continues, while the summary counters report zero Codex updates                                                              |
| `agent.sweep.sessions_read_failed`                    | Session records could not be read; the full error chain is logged, a warning is printed to stderr, and zero sessions are closed                                                 |
| `agent.bg_run.registry_read_failed`                   | The background-task registry could not be read; the session was treated as pending                                                                                              |
| `agent.sweep.github_client_unavailable`               | The GitHub client could not be initialized; merged-session cleanup was skipped                                                                                                  |
| `agent.sweep.pull_requests_fetch_failed`              | The batched pull request lookup failed; merged-session cleanup was skipped                                                                                                      |
| `agent.sweep.remote_control_check_failed`             | The Claude Code session registry could not be read or parsed; the session was treated as having a Remote Control connection                                                     |
| `agent.sweep.remote_control_active`                   | The timeout elapsed, but the live Claude Code process has a Remote Control connection; it was not signaled                                                                      |
| `agent.sweep.paused_process_started_after_pause`      | A live resume process started after the recorded pause time but has not yet remained idle for the configured timeout and start-time precision allowance; it was left active     |
| `agent.sweep.paused_process_start_time_ambiguous`     | A live resume process start time overlaps the pause timestamp's OS precision; it was left active                                                                                |
| `agent.sweep.paused_process_start_time_unavailable`   | The OS did not provide a live resume process start time; it was left active                                                                                                     |
| `agent.sweep.paused_session_within_idle_timeout`      | A Paused session was skipped before process lookup because its latest update is within the configured idle timeout                                                              |
| `agent.sweep.forked_resume_pane_identity_unconfirmed` | Pane and process session IDs did not both confirm the recorded session, so the process was not resolved                                                                         |
| `agent.sweep.signaled`                                | Live pid resolved; shutdown requested, status may stay Stopped                                                                                                                  |
| `agent.sweep.dry_run_signal`                          | Would have signaled if not in `--dry-run`                                                                                                                                       |
| `agent.sweep.paused`                                  | Process exit confirmed; status changed to Paused                                                                                                                                |
| `agent.sweep.dry_run_pause`                           | Would have confirmed Paused if not in `--dry-run`                                                                                                                               |
| `agent.sweep.codex_session_status_failed`             | Loading or updating a session's Codex status failed (`operation=load` / `update`, `session`, full `error` chain); the session was skipped and remaining sessions were processed |
| `agent.sweep.codex_turn_read_failed`                  | The latest Codex turn status could not be read; the session was skipped                                                                                                         |
| `agent.sweep.dry_run_codex_turn_failed`               | The latest Codex turn failed; the session would be marked Failed                                                                                                                |
| `agent.sweep.codex_turn_failed`                       | The latest Codex turn failed; the session status changed to Failed                                                                                                              |
| `agent.sweep.dry_run_codex_turn_interrupted`          | The latest Codex turn was interrupted; the session would be marked Stopped or WaitingInput if a permission request is pending                                                   |
| `agent.sweep.codex_turn_interrupted`                  | The latest Codex turn was interrupted; the session status changed to Stopped or WaitingInput if a permission request is pending                                                 |
| `agent.sweep.dry_run_close_merged`                    | Would have closed a session whose pull request is merged                                                                                                                        |
| `agent.sweep.merged_session_close_failed`             | The existing close path refused or failed for a merged session                                                                                                                  |
| `agent.sweep.merge_notification_failed`               | The merged-session close notification could not be sent                                                                                                                         |
| `agent.sweep.deferred_unreported_stop_failed`         | The deferred unreported-stop notification pass failed; the sweep continued and the summary reported zero notifications                                                          |
| `agent.sweep.deferred_unreported_stop_notified`       | The direct parent was notified after a delegated session remained stopped and silent through the quiet period                                                                   |
| `notification.merge_icon_failed`                      | The optional merge notification icon could not be downloaded or converted                                                                                                       |
| `agent.sweep.ctrl_d_timeout`                          | Codex remained alive after Ctrl+D; falling back to SIGTERM                                                                                                                      |
| `agent.sweep.ctrl_d_failed`                           | Sending Ctrl+D through tmux failed; falling back to SIGTERM                                                                                                                     |
| `agent.sweep.sigterm_failed`                          | SIGTERM to the resolved pid failed (non-ESRCH)                                                                                                                                  |
| `agent.sweep.redelivery_started`                      | A detached redelivery started for a session with a recent undelivered notification; with `dry_run=true` it was only counted                                                     |
| `agent.sweep.redelivery_scan_failed`                  | A session's undelivered notifications could not be read; the session was skipped and remaining sessions were processed                                                          |
| `agent.sweep.redelivery_failed`                       | The undelivered notification pass failed; the summary reports zero redeliveries started                                                                                         |
| `agent.sweep.summary`                                 | End-of-pass counters (`scanned` / `paused` / `codex_failed` / `codex_interrupted` / `redelivery_started` / `deferred_stop_notifications` / …)                                   |

### `agent peer notify`

| event                               | meaning                                                                                            |
| ----------------------------------- | -------------------------------------------------------------------------------------------------- |
| `agent.peer.notify.delivered`       | Message delivery succeeded; includes the recipient, optional sender, and delivery path             |
| `agent.peer.notify.failed`          | Message delivery failed; includes the recipient, optional sender, and error                        |
| `agent.peer.notify.record_failed`   | A Watch Web delivery record could not be saved or updated                                          |
| `agent.peer.notify.saved_for_retry` | Delivery failed in a way a retry could fix; the message was saved for redelivery                   |
| `agent.peer.notify.save_failed`     | Delivery failed and the message could not be saved; the command exits non-zero and alerts the user |
| `agent.peer.notify.alert_failed`    | The desktop notification about an unsaved message could not be sent                                |

### `agent composer`

| event                            | meaning                                                     |
| -------------------------------- | ----------------------------------------------------------- |
| `agent.composer.draft_protected` | An unsent composer draft keeps the session active           |
| `agent.composer.unrecognized`    | The composer could not be parsed; timeout uses `updated_at` |

### `agent crit`

| event                                         | meaning                                                                      |
| --------------------------------------------- | ---------------------------------------------------------------------------- |
| `agent.crit.add.registered`                   | A review URL was associated with a session                                   |
| `agent.crit.add.session_record_failed`        | Session review URL could not be recorded                                     |
| `agent.crit.add.pane_sync_failed`             | The review queue pane options or layout hook could not update                |
| `agent.crit.add.review_display_failed`        | An unrecorded review could not be displayed                                  |
| `agent.crit.expiry.shutdown_failed`           | A crit daemon linked only to an expired session could not be stopped         |
| `agent.crit.registration.status_failed`       | Crit status lookup failed; registration kept the supplied review URL         |
| `hitl.review_queue.session_not_alive`         | The editor session did not come alive before the queue labels were refreshed |
| `agent.review_queue.state_record_failed`      | The review queue state could not be saved to the session database            |
| `agent.review_queue.state_load_failed`        | The review queue state could not be loaded from the session database         |
| `agent.crit.monitor.start_failed`             | The lifecycle monitor could not be started                                   |
| `agent.crit.monitor.started`                  | A detached lifecycle monitor was spawned                                     |
| `agent.crit.monitor.start`                    | The detached monitor began watching a daemon                                 |
| `agent.crit.client_started`                   | A Crit client announced that it started waiting for a review                 |
| `agent.crit.monitor.client_check_failed`      | The monitor could not inspect Crit client connections                        |
| `agent.crit.monitor.client_record_failed`     | A Crit client found by lsof could not be recorded for exit watching          |
| `agent.crit.monitor.wait_state_update_failed` | The monitor could not update session review-wait state                       |
| `agent.crit.monitor.replacement_found`        | A replacement daemon is using the same port                                  |
| `agent.crit.monitor.replacement_check_failed` | The monitor could not check for a replacement daemon                         |
| `agent.crit.monitor.exit`                     | The daemon and associated pane links were cleaned up                         |
| `agent.crit.cleanup.*`                        | A best-effort cleanup step failed or was skipped                             |
| `agent.crit.notification.failed`              | The desktop notification could not be sent                                   |
| `agent.crit.open.floating_pane_requested`     | A tmux floating pane was requested for a review                              |
| `agent.crit.open.floating_pane_closed`        | A tmux floating pane was closed                                              |
| `agent.crit.open.failed`                      | Opening or closing the crit pane failed                                      |
| `agent.crit.open.failure_notice_failed`       | tmux could not display an open failure notice                                |

## Debugging recipes

### "Auto-compact is not firing"

1. Trigger a Stop hook (let `claude` finish a turn) and tail the log.
2. Walk the event chain:
   - No `agent.auto_compact.spawn` → the Stop hook never reached armyknife.
     Check `~/.claude/settings.json` and `ARMYKNIFE_SKIP_HOOKS`.
   - `agent.auto_compact.skipped reason=disabled` → enable it in `~/.config/armyknife`.
   - `agent.auto_compact.skipped reason=bg_task_pending` → expected; the next
     genuine Stop will consume the flag.
   - `agent.auto_compact.spawn` but no `agent.auto_compact.schedule.start` → the
     detached child died. Look for `agent.auto_compact.spawn_failed`.
   - `agent.auto_compact.schedule.armed` but no `agent.auto_compact.schedule.decision`
     after `idle_timeout_secs` → the worker was preempted;
     `agent.auto_compact.schedule.exit reason=preempted` should be present.
   - `agent.auto_compact.schedule.decision` other than `Compact` → look at the
     preceding `agent.auto_compact.schedule.inputs` event to see which input
     vetoed it (most often `context_tokens < min_context_tokens` for
     `BelowThreshold`).

### "Sweep should have paused this session"

```bash
a agent sweep --dry-run --timeout 1s   # forces every Stopped session to be a candidate
jq -c 'select(.session == "<id>")' ~/.cache/armyknife/logs/armyknife.log.$(date +%F)
```

`agent.sweep.dry_run_pause` means the session has no live agent process (probably
already exited) and would be confirmed Paused; `agent.sweep.dry_run_signal`
means a pid still resolves, so this pass would request shutdown (Ctrl+D only when
the Codex pid remains under its recorded pane, followed by SIGTERM if needed;
otherwise SIGTERM directly).

## Adding new events

When wiring a new lifecycle path:

- Create a span at the entry point with
  `tracing::info_span!("<area>", run_id = %short_run_id(), session = %session_id)`
  and either `enter()` (sync) or `.instrument(span)` (async). Every event
  below it inherits `run_id` automatically — the grouping is what makes the
  JSONL useful.
- Use a fully-qualified `event = "<area>.<verb>"` string. The area should
  match the span name (`agent.sweep`, `agent.auto_compact.schedule`, …) so
  `jq 'select(.event | startswith("<area>"))'` and
  `jq 'select(.span.name == "<area>")'` produce the same set.
- Pass values as fields, not formatted strings: `pid = pid` rather than
  `format!("pid={pid}")`. Prefer `Display` (`%expr`) over `Debug` (`?expr`)
  for fields you want to filter on cleanly.
- One concern per event. If two pieces of information would be queried
  independently, they belong on separate events.
