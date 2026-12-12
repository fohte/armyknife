# Agent session tracking

`a agent` records Claude Code and Codex lifecycle events so their sessions can be listed, resumed, and managed from tmux. Launch and close workflows are covered in [Agent sessions](sessions.md); engine and model selection is covered in [Profiles](profiles.md).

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
          { "type": "command", "command": "a agent hook session-start" }
        ]
      }
    ],
    "PostModelSwitch": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook post-model-switch" }
        ]
      }
    ],
    "UserPromptSubmit": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook user-prompt-submit" }
        ]
      }
    ],
    "PreToolUse": [
      {
        "hooks": [{ "type": "command", "command": "a agent hook pre-tool-use" }]
      }
    ],
    "PostToolUse": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook post-tool-use" }
        ]
      }
    ],
    "Notification": [
      {
        "hooks": [{ "type": "command", "command": "a agent hook notification" }]
      }
    ],
    "PermissionRequest": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook permission-request" }
        ]
      }
    ],
    "PermissionDenied": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook permission-denied" }
        ]
      }
    ],
    "Stop": [
      { "hooks": [{ "type": "command", "command": "a agent hook stop" }] }
    ],
    "StopFailure": [
      {
        "hooks": [{ "type": "command", "command": "a agent hook stop-failure" }]
      }
    ],
    "SessionEnd": [
      {
        "hooks": [{ "type": "command", "command": "a agent hook session-end" }]
      }
    ]
  }
}
```

### Codex

Add the supported events to Codex's `hooks.json`. Pass `--engine codex` to every command so armyknife does not interpret the event as a Claude Code hook.

| Codex event         | Command                                          |
| ------------------- | ------------------------------------------------ |
| `SessionStart`      | `a agent hook session-start --engine codex`      |
| `UserPromptSubmit`  | `a agent hook user-prompt-submit --engine codex` |
| `PreToolUse`        | `a agent hook pre-tool-use --engine codex`       |
| `PostToolUse`       | `a agent hook post-tool-use --engine codex`      |
| `PermissionRequest` | `a agent hook permission-request --engine codex` |
| `Stop`              | `a agent hook stop --engine codex`               |
| `SessionEnd`        | `a agent hook session-end --engine codex`        |

For example, a Codex `Stop` entry has this shape:

```json
{
  "hooks": {
    "Stop": [
      {
        "matcher": ".*",
        "hooks": [
          { "type": "command", "command": "a agent hook stop --engine codex" }
        ]
      }
    ]
  }
}
```

The handlers read the provider's JSON event from stdin. The event names and input parsing are defined in [`hook.rs`](../../src/commands/agent/hook.rs) and [`types.rs`](../../src/commands/agent/types.rs).

## Recorded state

The session record includes its engine, working directory, lifecycle status, and available model and effort metadata. A hook normally finds its tmux pane through process ancestry. Claude Code's `SessionStart` and first `UserPromptSubmit` also store the session ID in the pane, which lets `a agent resume` find it later.

Codex hooks may run in a shared app-server daemon outside the pane's process tree. Armyknife then matches the hook's thread ID to a pane option written by the launcher, and binds the session only when exactly one matching pane has a live Codex process. Ambiguous or missing matches leave the session unbound. See [`pane_binding.rs`](../../src/commands/agent/hook/pane_binding.rs) and [`codex.rs`](../../src/commands/agent/codex.rs).

Claude Code records the model from `SessionStart` or `PostModelSwitch`; if neither provides one, it can read the latest assistant model from the transcript. Effort is recorded when a hook provides it. Codex records model metadata from hooks and effort metadata from its transcript. See [`session_metadata.rs`](../../src/commands/agent/hook/session_metadata.rs).

| Status         | Meaning                                                                                    |
| -------------- | ------------------------------------------------------------------------------------------ |
| `Running`      | The session is working.                                                                    |
| `WaitingInput` | The session is waiting for user input or a permission decision.                            |
| `Stopped`      | The main turn is idle and waiting for another prompt; background work can still be active. |
| `Paused`       | Armyknife stopped an idle process while keeping its record resumable.                      |
| `Ended`        | The session ended or was explicitly closed; its record may remain available for resume.    |
| `Failed`       | The agent reported a failed turn, such as an API error.                                    |

`PermissionRequest` records a pending decision and may wait for a response from watch-web or the terminal. A matching later event clears the pending request. Claude Code's `PermissionDenied` records the blocked operation for watch-web without changing the session status. Permission notifications are delayed so a later event can resolve a request before a notification is shown. Codex automatic review can extend that delay when its global configuration enables it.

A Claude Code `Stop` normally records `Stopped`. If the stop is not classified, armyknife asks the agent to report why it stopped and keeps the session `Running` until that response arrives. `StopFailure` marks it `Failed`; the next user prompt returns it to `Running` when no permission request is pending. These transitions are handled in [`hook.rs`](../../src/commands/agent/hook.rs).

`Paused` and `Ended` are different: `Paused` means armyknife stopped an idle process and can resume it; `Ended` means the agent exited or a close/takeover was confirmed. Claude Code's `SessionEnd` confirms an exit. Codex may fire `SessionEnd` during app-server shutdown, so that event records `Stopped` (or preserves `Paused`); `a agent codex`, `a agent resume`, and `a agent close` mark Codex `Ended` after confirming exit. See [`session_lifecycle.rs`](../../src/commands/agent/hook/session_lifecycle.rs).

On `SessionStart`, armyknife starts stale-session cleanup in the background and configures tmux pane lifecycle hooks when it can identify the tmux server. This recovers records after a tmux server crash and archives sessions whose pane or working directory is gone.

## Inspecting the current context

Run `a agent current` inside a supported agent process to identify the detected engine. Armyknife checks process ancestry first, then the `CLAUDECODE` and `CODEX_SESSION_ID` environment variables; it exits with status 1 when neither engine is detected. Commands that need to identify their caller resolve session IDs in this order: `ARMYKNIFE_SESSION_ID`, `CLAUDE_CODE_SESSION_ID`, then `CODEX_SESSION_ID`, as implemented in [`env_var.rs`](../../src/shared/env_var.rs).

Set `ARMYKNIFE_CC_HOOK_LOG` in the agent process environment to `debug` to log successful hook calls as well as errors, or to `off` to disable hook logs. The default records errors only. Debug logs include raw event input, so treat them as sensitive. The setting is read in [`hook.rs`](../../src/commands/agent/hook.rs).
