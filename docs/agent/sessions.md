# Agent sessions

Use `a agent new` to start a session in tmux, `a agent resume` to continue a recorded session, and `a agent close` to end one. Session state and provider hook setup are described in [Session tracking](session-tracking.md); launch engine and model selection is described in [Profiles](profiles.md).

## Start a session

Start in the current repository without creating a worktree:

```sh
a agent new --prompt "Inspect the sample parser"
```

Without `--worktree`, the session uses the current directory or the repository containing `-R`. When the target is the same repository as the caller's tracked session, armyknife splits the caller's tmux pane and focuses the new pane. For a different repository, it opens and focuses a window in that repository's tmux session. The initial prompt is sent after the engine starts.

Use [`worktrees.md`](worktrees.md) for launches that need an isolated Git worktree. The engine, model, and effort passed to the new process follow the selected launch profile; see [`profiles.md`](profiles.md). A work type selected at launch is covered in [`work-types.md`](work-types.md).

`a agent codex` wraps a direct Codex CLI invocation. In tmux it records the new Codex thread in the current pane so later commands can find it. If the shared Codex app-server is unavailable, or the command runs outside tmux, Codex starts without that pane binding. The wrapper marks the session ended after exit when it can resolve the pane's session ID. See [`codex.rs`](../../src/commands/agent/codex.rs).

## Resume a session

Resume the session bound to the current pane, or pass a session ID explicitly:

```sh
a agent resume
a agent resume sample-session
```

When no ID is supplied, `a agent resume` reads it from the current pane's armyknife session option. If the session record exists, resume uses its recorded engine, working directory, and effort. An explicit `--engine` overrides the stored engine; when no record exists, resume defaults to Claude Code. It does not use the current default engine, so changing launch defaults does not switch the engine of an existing session. Resume fails if the recorded working directory no longer exists. These rules are implemented in [`resume.rs`](../../src/commands/agent/resume.rs).

## Close a session

Close the session in the current pane or target a session ID:

```sh
a agent close
a agent close sample-session
```

Unless `--force` is used, close protects sessions that are running, waiting for input, have pending background or agent work, or contain an unsent draft. It sends Ctrl+D first, then escalates to SIGTERM if the agent does not exit; it removes the pane only after confirming the process has exited. Pending permission requests must be resolved before a normal close. See [`safety.rs`](../../src/commands/agent/close/safety.rs) and [`close.rs`](../../src/commands/agent/close.rs).

A tracked session without tmux pane information is marked ended without sending input to or stopping a process. Normal safety checks still apply before it is marked ended.

Use `--child` only from a tracked session and only for one of its direct children. If closing a session would leave living direct children behind, choose `--children close` to close descendants with it or `--children keep` to leave them running; without either choice, close stops before shutting down the target.

When a session is in a linked worktree, close may also remove the worktree. The process checks and deletion rules are documented in [`worktrees.md`](worktrees.md); lifecycle hooks are documented under [pre-session-start](../hooks.md#pre-session-start).
