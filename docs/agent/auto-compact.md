# Auto-compact

Auto-compact runs Claude Code's `/compact` after a Stop event has remained idle long enough to avoid interrupting active work, while the prompt cache is still warm. This avoids waiting for the hard context limit, which can interrupt an in-flight workflow.

The Stop hook starts a detached timer and returns immediately. When the timer expires, armyknife checks the session again, signals the live Claude Code process if it can be resolved, and resumes the same session with `/compact` in print mode. A new Stop event replaces the earlier timer for that pane when the pane is known.

When armyknife starts the automatic compact-resume process, it clears the paused session's persistent-skill context marker. After compaction succeeds, the next `SessionStart` with `source=resume` injects the current `SKILL.md` again for a persistent work type.

## Configuration

Configure the feature under `agent.auto_compact`. Keep `idle_timeout` slightly shorter than the prompt-cache lifetime for the account in use. For an account with a one-hour cache lifetime:

```yaml
agent:
  auto_compact:
    idle_timeout: 55m
```

`min_context_tokens` sets the minimum recent context size that justifies compaction. The measured size comes from the latest assistant turn's usage record, so the threshold does not depend on the model's advertised context window. If the transcript or usage record cannot be read, armyknife skips compaction rather than guessing. See [config-schema.json](../config-schema.json) for setting descriptions and defaults.

## When compaction is skipped

At wake-up, the session must still be `Stopped`, have no pending background task, and have enough recent context to benefit from compaction. Armyknife also skips if the user has changed the prompt composer while the timer was waiting or the branch has a merged pull request. A session that was resumed, paused, or ended during the wait is left alone, and so is one that started another turn during the wait, even if that turn was interrupted.

The `idle_timeout` is measured from the Stop hook, not from general session-record updates. This matters because Claude Code can emit hook activity while the user remains idle. The timer's decision is logged; see the investigation steps below when a session does not compact.

## Transcript slimming

On a Claude `SessionStart` event with `source=compact`, armyknife schedules transcript slimming in a detached worker when the transcript exceeds its size threshold. With the Claude hooks installed, this also covers a manually invoked `/compact`. The compaction hook returns without waiting; armyknife's own auto-compact invocation skips other hooks but carries a marker that enables this slim operation. Slimming rewrites records before the latest compact boundary, preserves UUIDs that the boundary marks as needed, and leaves records at and after the boundary intact. It drops API request records, reduces `toolUseResult` to task-related metadata including identifiers and status indicators, and preserves `answers` and `questions`. It replaces embedded image data with text placeholders and clears payloads from `invoked_skills`, `deferred_tools_*`, `prompt_snapshot`, `instructions`, and `hook_success` attachments while retaining their type and UUID links.

The rewrite uses a temporary file and locks the session and transcript. Concurrent complete transcript appends are reconciled into the replacement. If an existing writer cannot be reconciled, the worker reports an error instead of silently losing appended records; an incomplete appended row is saved for recovery.

To slim a transcript manually, pass its Claude Code session ID and project directory:

```sh
a agent transcript slim sample-session --cwd /path/to/project
```

The command modifies the transcript in place. See `a agent transcript slim --help` for its arguments and [transcript implementation](../../src/commands/agent/transcript/slim.rs) for the transformation details.

## Investigating auto-compact

Set `$LOG` to today's release-build log path from the log-path section in [logging](../logging.md); use the development log directory for development builds:

```sh
LOG="$HOME/.cache/armyknife/logs/armyknife.log.$(date +%F)"
jq -c 'select(.session == "sample-session")' "$LOG"
```

- If no `agent.auto_compact.spawn` record appears after a Stop, verify the Stop hook registration in [session tracking setup](session-tracking.md#setup) and check that `ARMYKNIFE_SKIP_HOOKS` is not suppressing it.
- A `skipped` record with `reason=disabled` means auto-compact was disabled when the hook ran. `reason=bg_task_pending` is expected while a background task or subagent is still active; the next genuine Stop event gets another chance to schedule compaction.
- If the worker was spawned but no schedule start appears, inspect the spawn failure record.
- If `agent.auto_compact.schedule.armed` appears without `agent.auto_compact.schedule.decision`, check for `agent.auto_compact.schedule.exit` with `reason=preempted`; a newer Stop replaced that timer.
- When the decision is not `Compact`, inspect it alongside the immediately preceding `agent.auto_compact.schedule.inputs` record. A non-`Stopped` status means the session resumed or otherwise left the stopped state; `PromptChanged` means another turn started during the wait; `BgTaskPending` means background work remains; `BranchMerged` means the branch is merged; `UserTyping` means the prompt input changed during the wait. `BelowThreshold` usually means `context_tokens` is below `min_context_tokens`; a missing `context_tokens` means the transcript or usage record could not be read.

Implementation: [auto-compact scheduler](../../src/commands/agent/auto_compact/schedule.rs), [compact hook trigger](../../src/commands/agent/compact_transcript_slim.rs), [decision rules](../../src/commands/agent/auto_compact/decision.rs), and [transcript worker](../../src/commands/agent/transcript/slim/worker.rs).
