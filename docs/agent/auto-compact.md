# Auto-compact

Auto-compact runs Claude Code's `/compact` after a Stop event has remained idle long enough to avoid interrupting active work, while the prompt cache is still warm. This avoids waiting for the hard context limit, which can interrupt an in-flight workflow.

The Stop hook starts a detached timer and returns immediately. When the timer expires, armyknife checks the session again, signals the live Claude Code process if it can be resolved, and resumes the same session with `/compact` in print mode. A new Stop event replaces the earlier timer for that pane when the pane is known.

## Configuration

Configure the feature under `agent.auto_compact`. Keep `idle_timeout` slightly shorter than the prompt-cache lifetime for the account in use. For an account with a one-hour cache lifetime:

```yaml
agent:
  auto_compact:
    idle_timeout: 55m
```

`min_context_tokens` sets the minimum recent context size that justifies compaction. The measured size comes from the latest assistant turn's usage record, so the threshold does not depend on the model's advertised context window. If the transcript or usage record cannot be read, armyknife skips compaction rather than guessing. See [config-schema.json](../config-schema.json) for setting descriptions and defaults.

## When compaction is skipped

At wake-up, the session must still be `Stopped`, have no pending background task, and have enough recent context to benefit from compaction. Armyknife also skips if the user has changed the prompt composer while the timer was waiting or the branch has a merged pull request. A session that was resumed, paused, or ended during the wait is left alone.

The `idle_timeout` is measured from the Stop hook, not from general session-record updates. This matters because Claude Code can emit hook activity while the user remains idle. The timer's decision is logged; see the investigation steps below when a session does not compact.

## Transcript slimming

After an automatic compact, armyknife schedules transcript slimming in a detached worker when the Claude Code transcript exceeds its size threshold. The compaction hook returns without waiting. Slimming rewrites records before the latest compact boundary, while preserving UUIDs that the boundary marks as needed and leaving records at and after the boundary intact. It removes redundant request and attachment payloads and replaces embedded image data with text placeholders.

The rewrite uses a temporary file and locks the session and transcript. Concurrent complete transcript appends are reconciled into the replacement. If an existing writer cannot be reconciled, the worker reports an error instead of silently losing appended records; an incomplete appended row is saved for recovery.

To slim a transcript manually, pass its Claude Code session ID and project directory:

```sh
a agent transcript slim sample-session --cwd /path/to/project
```

The command modifies the transcript in place. See `a agent transcript slim --help` for its arguments and [transcript implementation](../../src/commands/agent/transcript/slim.rs) for the transformation details.

## Investigating auto-compact

Use the log location and JSONL setup in [logging](../logging.md), then inspect the records for the affected session:

```sh
jq -c 'select(.session == "sample-session")' "$LOG"
```

- If no `agent.auto_compact.spawn` record appears after a Stop, verify the Stop hook registration in [session tracking setup](session-tracking.md#setup) and check that `ARMYKNIFE_SKIP_HOOKS` is not suppressing it.
- A `skipped` record with `reason=disabled` means auto-compact was disabled when the hook ran. `reason=bg_task_pending` is expected while a background task is still active.
- If the worker was spawned but no schedule start appears, inspect the spawn failure record. If a timer was armed but no decision followed, look for cancellation or worker exit records.
- When a decision is not to compact, inspect the preceding inputs record to see whether the session resumed, work was still pending, the branch was merged, or the context threshold was not met.

Implementation: [auto-compact scheduler](../../src/commands/agent/auto_compact/schedule.rs), [decision rules](../../src/commands/agent/auto_compact/decision.rs), and [transcript worker](../../src/commands/agent/transcript/slim/worker.rs).
