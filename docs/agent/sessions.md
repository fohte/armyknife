# Agent sessions

Use `a agent new` to start a session in tmux, `a agent resume` to continue a recorded session, and `a agent close` to end one. Session state and provider hook setup are described in [Session tracking](session-tracking.md); launch engine and model selection is described in [Profiles](profiles.md).

Run `a agent help --all` to list all public agent commands.

## Start a session

Start in the current repository without creating a worktree:

```sh
a agent new --prompt "Inspect the sample parser"
```

Without `--worktree`, the session uses the current directory or the repository containing `-R`. When the target is the same repository as the caller's tracked session, armyknife splits the caller's tmux pane; for a different repository, it opens a window in that repository's tmux session. A launch from a regular shell focuses the new pane or window. When `CLAUDECODE` is set, the caller has a tracked session ID, or the launch comes from watch-web, it runs in the background and keeps the caller's focus.

With `--prompt`, armyknife delivers the prompt after starting the engine. A Claude launch requires exactly one Claude pane in the layout and sends the prompt through Claude's messaging socket. If the pane location, socket, or delivery cannot be resolved after pane creation, the command returns an error and leaves the pane open without the prompt. A Codex launch requires exactly one Codex pane and a running shared app-server; armyknife connects before opening the pane and sends the prompt through `turn/start`. If armyknife cannot [bind the pane to the created thread](session-tracking.md#recorded-state) or the app-server rejects that request, the command returns an error and leaves the pane open without the prompt. If delivery was sent but cannot be confirmed, armyknife reports a warning and does not retry through command-line arguments. See [`claude.rs`](../../src/infra/tmux/layout/claude.rs) and [`codex.rs`](../../src/infra/tmux/layout/codex.rs).

Use [`worktrees.md`](worktrees.md) for launches that need an isolated Git worktree. The engine, model, and effort passed to the new process follow the selected launch profile; see [`profiles.md`](profiles.md). A work type selected at launch is covered in [`work-types.md`](work-types.md).

`a agent codex` wraps a direct Codex CLI invocation. In tmux it records the new Codex thread in the current pane so later commands can find it. If the shared Codex app-server is unavailable, or the command runs outside tmux, Codex starts without that pane binding. Concurrent launches from the same directory are serialized when armyknife can bind their threads to tmux panes; a launch fails if another startup holds that binding lock too long. After exit, the wrapper updates the session as described in [`session-tracking.md`](session-tracking.md), when it can resolve the pane's session ID. See [`codex.rs`](../../src/commands/agent/codex.rs).

## Resume a session

Resume the session bound to the current pane, or pass a session ID explicitly:

```sh
a agent resume
a agent resume sample-session
```

When no ID is supplied, `a agent resume` reads it from the current pane's armyknife session option. If the session record exists, resume uses its recorded engine, working directory, and effort. An explicit `--engine` overrides the stored engine; when no record exists, resume picks the engine from the session ID (UUIDv7 is Codex, UUIDv4 is Claude) and otherwise defaults to Claude Code. It does not use the current default engine, so changing launch defaults does not switch the engine of an existing session. Resume fails if the recorded working directory no longer exists. These rules are implemented in [`resume.rs`](../../src/commands/agent/resume.rs).

`codex resume` asks before unarchiving an archived thread, so `a agent resume` unarchives it through the app-server first. Message delivery unarchives it when `thread/resume` is refused for that reason.

A Claude Code session marked for a model update through watch-web's restart-all API also gets `--model` with the alias of its recorded model's family (`opus`, `sonnet`, `haiku`, or `fable`, keeping a `[1m]` suffix), which selects the latest model of that family. The mark is removed when a turn finishes after such a resume, so a model chosen with `/model` afterwards is kept. Cancelling a reserved when-idle restart removes it too. A session with no recorded model takes the family of the last response in its transcript. When that names none of these families, or the recorded model is outside them, the session resumes without `--model`. The API request is defined in [`restart_all.rs`](../../src/commands/agent/watch_web/actions/restart_all.rs).

## Close a session

Close the session in the current pane or target a session ID:

```sh
a agent close
a agent close sample-session
```

Unless `--force` is used, close protects sessions that are running, waiting for input, have pending background or agent work, or contain an unsent draft. It sends Ctrl+D first, then escalates to SIGTERM if the agent does not exit; it removes the pane only after confirming the process has exited. Pending permission requests must be resolved before a normal close. Codex fires no `Stop` hook for a failed or interrupted turn, so the session can stay recorded as running. For a session with a tmux pane, close reads the latest turn from the app server and does not treat the session as running if that turn failed or was interrupted. See [`safety.rs`](../../src/commands/agent/close/safety.rs) and [`close.rs`](../../src/commands/agent/close.rs).

When [watch-web](watch-web.md) closes a session after a confirmation, it also stops the `a agent bg run` and `a agent bg auto` tasks of each session it closes. This happens after the safety checks and before the agent exits, with SIGTERM and then SIGKILL to whatever is left. Their completion notifications are discarded. If a process survives, the session stays open and the error names the task. `a agent close`, including `--force`, leaves these tasks running. A command that is not yet registered as a task at that point, such as a `bg auto` command still in its foreground window or one the agent starts while exiting, can keep running. A process running as another user, such as through `sudo`, can also keep running: macOS does not let it be inspected, so the session closes without an error.

A tracked session without tmux pane information is marked ended without sending input to or stopping a process. Normal safety checks still apply before it is marked ended.

Use `--child` only from a tracked session and only for one of its direct children. `--force` does not bypass this check. For a worktree target, every matching tracked session must be a direct child; armyknife validates all candidates before closing any, and stops without closing them if one is missing or invalid. If closing a session would leave living direct children behind, choose `--children close` to close descendants with it or `--children keep` to leave them running; without either choice, close stops before shutting down the target.

When closing a session ID in a linked worktree, close may also remove the worktree. Without `--force`, uncommitted or untracked changes stop a worktree close before any session is closed. Before removal, armyknife checks that the worktree still uses the branch selected for deletion; a changed branch aborts removal even with `--force`. Worktree deletion confirmations must be answered through terminal stdin; piped input is rejected. The process checks and deletion rules are documented in [`worktrees.md`](worktrees.md); lifecycle hooks are documented under [pre-session-start](../hooks.md#pre-session-start). See [`worktree.rs`](../../src/commands/agent/close/worktree.rs) and [`worktree_delete.rs`](../../src/shared/worktree_delete.rs).
