# Agent session tracking

`a agent` records Claude Code and Codex lifecycle events so their sessions can be listed, resumed, and managed from tmux. Launch and close workflows are covered in [Agent sessions](sessions.md); engine and model selection is covered in [Profiles](profiles.md).

`a ag` is a visible alias for `a agent`; `a cc` is a hidden compatibility alias used by existing hooks and tmux configuration. Both aliases are defined in [`cli.rs`](../../src/cli.rs).

## Setup

Register provider hooks once. Keep existing entries in each file and add these commands under its top-level `hooks` object.

### Claude Code

Add the following entries to `~/.claude/settings.json`:

```json
{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event session-start" }
        ]
      }
    ],
    "PostModelSwitch": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "a agent hook event post-model-switch"
          }
        ]
      }
    ],
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "a agent hook event user-prompt-submit"
          }
        ]
      }
    ],
    "PreToolUse": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event pre-tool-use" }
        ]
      }
    ],
    "PostToolUse": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event post-tool-use" }
        ]
      }
    ],
    "Notification": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event notification" }
        ]
      }
    ],
    "PermissionRequest": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "a agent hook event permission-request"
          }
        ]
      }
    ],
    "PermissionDenied": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "a agent hook event permission-denied"
          }
        ]
      }
    ],
    "Stop": [
      { "hooks": [{ "type": "command", "command": "a agent hook event stop" }] }
    ],
    "StopFailure": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event stop-failure" }
        ]
      }
    ],
    "Interrupt": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event interrupt" }
        ]
      }
    ],
    "SessionEnd": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook event session-end" }
        ]
      }
    ]
  }
}
```

The `Interrupt` hook requires Claude Code v2.1.335 or later. It records `Stopped` as soon as the main turn is interrupted; without it, an interrupted session counts as running until an `idle_prompt` notification arrives.

Claude Code provides `CLAUDE_ENV_FILE` only during `SessionStart`. The `SessionStart` hook writes `ARMYKNIFE_SESSION_ID` there so later shell commands can resolve their calling session. Without this hook, commands such as `a agent new`, `a agent close --child`, and commit attribution may not be able to identify their caller. Codex has no equivalent env file and exposes its session ID as `CODEX_SESSION_ID`.

### Codex

Add the supported events to Codex's `hooks.json`. Pass `--engine codex` to every command so armyknife does not interpret the event as a Claude Code hook.

| Codex event         | Command                                                |
| ------------------- | ------------------------------------------------------ |
| `SessionStart`      | `a agent hook event session-start --engine codex`      |
| `UserPromptSubmit`  | `a agent hook event user-prompt-submit --engine codex` |
| `PreToolUse`        | `a agent hook event pre-tool-use --engine codex`       |
| `PostToolUse`       | `a agent hook event post-tool-use --engine codex`      |
| `PermissionRequest` | `a agent hook event permission-request --engine codex` |
| `Stop`              | `a agent hook event stop --engine codex`               |
| `SessionEnd`        | `a agent hook event session-end --engine codex`        |

For example, a Codex `Stop` entry has this shape:

```json
{
  "hooks": {
    "Stop": [
      {
        "matcher": ".*",
        "hooks": [
          {
            "type": "command",
            "command": "a agent hook event stop --engine codex"
          }
        ]
      }
    ]
  }
}
```

The handlers read the provider's JSON event from stdin. The event names and input parsing are defined in [`hook.rs`](../../src/commands/agent/hook.rs) and [`types.rs`](../../src/commands/agent/types.rs).

Codex has no `Notification` or `PostModelSwitch` event, so do not register those hooks. Register `SubagentStop` separately as described in [agent delegation](delegation.md).

## Recorded state

The session record includes its engine, working directory, lifecycle status, and available model and effort metadata. A hook normally finds its tmux pane through process ancestry. Claude Code's `SessionStart` and first `UserPromptSubmit` also store the session ID in the tmux pane option `@armyknife-last-agent-session-id`, which lets `a agent resume` find it later. Reads fall back to `@armyknife-last-claude-code-session-id` for existing panes that still have the old option. Both option names are defined in [`types.rs`](../../src/commands/agent/types.rs).

For a persistent Claude Code work type, the session's `persistent_skill` field records the resolved skill name and path, version known to be in context, context role, injection time, any pending chunk-delivery progress, and the last resolution or rendering error. This state lets hooks detect skill changes and continue multi-part delivery across events. Codex keeps the persistent `work_type` role but does not use `persistent_skill` for content injection.

Codex hooks may run in a shared app-server daemon outside the pane's process tree. Armyknife then matches the hook's thread ID to a pane option written by the launcher, and binds the session only when exactly one matching pane has a live Codex process. When `a agent new` sends the initial prompt, it writes the option before starting the first turn, so the hooks of that turn can bind the session even if the turn ends in an error. Ambiguous or missing matches leave the session unbound. See [`pane_binding.rs`](../../src/commands/agent/hook/pane_binding.rs) and [`codex.rs`](../../src/commands/agent/codex.rs).

Claude Code records the model from `SessionStart` or `PostModelSwitch`; if neither provides one, it can read the latest assistant model from the transcript. Effort is recorded when a hook provides it. Codex records model metadata from hooks and effort metadata from its transcript. See [`session_metadata.rs`](../../src/commands/agent/hook/session_metadata.rs).

| Status         | Meaning                                                                                    |
| -------------- | ------------------------------------------------------------------------------------------ |
| `Running`      | The session is working.                                                                    |
| `WaitingInput` | The session is waiting for user input or a permission decision.                            |
| `Stopped`      | The main turn is idle and waiting for another prompt; background work can still be active. |
| `Paused`       | The agent process was stopped, but the user did not end the session; it can be resumed.    |
| `Ended`        | The session ended or was explicitly closed; its record may remain available for resume.    |
| `Failed`       | The agent reported a failed turn, such as an API error.                                    |

While any agent's permission request is pending, the session stays `WaitingInput`, except that a failed main turn records `Failed`. Resolving the last request gives the status the session would have had without it: `Running`, `Stopped`, or `Failed`, depending on the main turn. Resolving a request does not change whether the session is [unread](tmux.md#unread-stopped-sessions). A session that was `Paused` before the request returns to `Stopped`, and one that became `Paused` or `Ended` during the wait keeps that status. See [`status.rs`](../../src/commands/agent/types/status.rs).

`PermissionRequest` records a pending decision and may wait up to 590 seconds for a response from watch-web or the terminal. If it times out, armyknife removes the pending request and returns a deny decision with `interrupt: false`. If the terminal resolves the request first, the hook exits without returning a decision. Claude Code can return answers to `AskUserQuestion` through `updatedInput`. Approving `ExitPlanMode` also returns the original tool input as `updatedInput`, because Claude Code otherwise ignores the allow and keeps showing the prompt. Codex can do neither because its `PermissionRequest` hook does not support `updatedInput`. A pending request is cleared from the session when the hook receives a decision, including the timeout deny, or by a matching later event. A `Stopped`, `Paused`, or `Ended` session also drops its pending requests when it is loaded, because nobody can answer them any more. A denied main-thread request also clears the current tool. Claude Code's `PermissionDenied` records the blocked operation for watch-web without changing the session status. See [`permission_request.rs`](../../src/commands/agent/hook/permission_request.rs).

Permission notifications are delayed so a later event can resolve a request before the notification is shown. Codex notifications use the longer automatic-review delay when the top-level `approvals_reviewer = "auto_review"` setting is present in `$CODEX_HOME/config.toml` (default `~/.codex/config.toml`). Armyknife cannot see profile-scoped settings or launch-only `codex -c` overrides. A global `auto_review` value therefore keeps the longer delay even when an override changes review behavior; without the global value, a notification may arrive while an override review is running. This check is implemented in [`permission_notification.rs`](../../src/commands/agent/hook/permission_notification.rs).

A Claude Code `Stop` normally records `Stopped`. If the stop is not classified, armyknife asks the agent to report why it stopped and keeps the session `Running` until that response arrives. `StopFailure` marks it `Failed`; the next user prompt returns it to `Running` when no permission request is pending. These transitions are handled in [`hook.rs`](../../src/commands/agent/hook.rs).

Running background tasks and subagents of a Claude Code session are taken from each `Stop` and updated by `PostToolUse` in between. `StopFailure` and `Interrupt` report no task list, so they drop only the work the transcript shows as finished. See [`background_tasks.rs`](../../src/commands/agent/hook/background_tasks.rs).

`Paused` and `Ended` are different: `Paused` means armyknife or the system (such as the OOM killer or a reboot) stopped the agent and the session can be resumed; `Ended` means the user exited the agent or a close/takeover was confirmed. A takeover (a new session starting in a pane) ends only the session that the pane option named before it was overwritten, and only if that session's record still points at the pane (see [`pane_takeover.rs`](../../src/commands/agent/hook/pane_takeover.rs)). Claude Code's `SessionEnd` confirms an exit, except when its reason is `other`, which a closed pane and a signaled process both report. Such an event records `Ended` when the recorded tmux server is running without the pane or the session has no pane, and `Paused` when the pane remains or the server cannot be queried. Closing a server's last pane also stops the server, so that session may be recorded as `Paused`. A Claude Code process killed with `SIGKILL` runs no hook, so its record keeps the previous status until [sweep](sweep.md) marks it `Paused`. For a record without a tmux pane, sweep checks Claude's process registry and resume arguments. It keeps the existing status when neither lookup resolves a process and no previous shutdown request set `sweep_signaled`.

Codex may fire `SessionEnd` during app-server shutdown, so that event records `Stopped` (or preserves `Paused`). `a agent codex` and `a agent resume` record `Paused` when a signal kills the Codex process and `Ended` on any other exit, but leave a record as it is when it is already `Paused` or sweep asked it to stop. A tmux server shutdown or a reboot can also stop these wrappers before they record anything; the record then keeps the status it had until sweep marks it `Paused` the same way. `a agent close` marks Codex `Ended`. See [`session_lifecycle.rs`](../../src/commands/agent/hook/session_lifecycle.rs).

On `SessionStart`, armyknife starts stale-session cleanup in the background and configures tmux pane lifecycle hooks when it can identify the tmux server. Cleanup archives sessions whose pane or working directory is gone. A pane on a stopped tmux server counts as unknown, not gone, because restoring tmux brings it back. A `Paused` session untouched for seven days is archived too, unless its pane may still belong to it.

Archiving keeps unanswered proposals and todos, which can be answered once the session is restored, and until-done waits, which do not resume the session before then. Seven days after archiving, cleanup deletes the record along with its cards, unless it is a `Paused` record whose pane may still belong to it or an ancestor of a session that is still kept. See [`cleanup.rs`](../../src/commands/agent/store/cleanup.rs).

## Inspecting the current context

Run `a agent current` inside a supported agent process to identify the detected engine. Armyknife checks process ancestry first, then the `CLAUDECODE` and `CODEX_SESSION_ID` environment variables; it exits with status 1 when neither engine is detected. Commands that need to identify their caller resolve session IDs in this order: `ARMYKNIFE_SESSION_ID`, `CLAUDE_CODE_SESSION_ID`, then `CODEX_SESSION_ID`, as implemented in [`env_var.rs`](../../src/shared/env_var.rs).

Set `ARMYKNIFE_CC_HOOK_LOG` in the agent process environment to `debug` to log successful hook calls as well as errors, or to `off` to disable hook logs. The default records errors only. Debug logs include raw event input, so treat them as sensitive. The setting is read in [`hook.rs`](../../src/commands/agent/hook.rs); hook log files use the shared location described in [logging](../logging.md).
