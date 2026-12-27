# Agent sessions in tmux

Armyknife associates tracked sessions with tmux panes so that session actions, window indicators, and restore hooks can find the same conversation after pane changes. Configure the agent hooks described in [session tracking setup](session-tracking.md#setup) before relying on these integrations.

## Window status and title

Agent hooks keep two window-scoped tmux options current: `@armyknife-cc-window-status` contains the status symbols for sessions in the window, and `@armyknife-cc-window-title` contains the first non-empty session title in pane order. If no session has a title, the title option is empty and the format below falls back to tmux's window name (`#W`).

Reference the options from `window-status-format`:

```tmux
set -g window-status-format '#{@armyknife-cc-window-status}#I:#{?#{@armyknife-cc-window-title},#{@armyknife-cc-window-title},#W}'
```

The status option is updated when session state changes, and the status bar is refreshed only when the rendered status or title changes. The symbols have the meanings described in [Agent Watch](watch.md). Use `a agent tmux window-status <window_id>` to print the status on demand for inspection or for a polling-based format.

## Pane borders

Agent hooks write pane-scoped options for session status, the configured agent status kind, and the icon and color of the session's [work type](work-types.md#display-settings) or of the fallback marker. The panes of ended sessions do not get the fallback marker. `a agent watch` also refreshes the linked tq task options after task data is fetched. Reference them from `pane-border-format`:

```tmux
set -g pane-border-format '#{@armyknife-cc-pane-status}#{@armyknife-agent-status-kind}#{@armyknife-cc-pane-work-type} #{@armyknife-tq-task}'
```

`@armyknife-tq-task` contains `##<number> <title>` for a linked task. The doubled `##` escapes tmux format parsing so the task number's `#` renders literally. `@armyknife-tq-closed` is set to `1` only when tq reports the task as closed. Both options are refreshed when `a agent watch` fetches task data.

## Unread stopped sessions

The `✱` marker is shown only for stopped sessions without a read timestamp. A completed main turn, a resumed session, and a Codex failure found by [sweep](sweep.md) clear the timestamp; a session created by rewind starts without one. Permission waits and Claude Code's `StopFailure` keep the existing timestamp. An interrupted turn keeps or receives a read timestamp; armyknife detects interruption from Claude Code's `Interrupt` hook or `idle_prompt` notification, or for Codex from `SessionEnd` and sweep. For watch-web read behavior, see [opening a conversation](watch-web.md#opening-a-conversation-marks-unopened-replies-read). To mark an unread stopped session read when focus changes through tmux key bindings or the mouse, add this hook to tmux configuration:

```tmux
set-hook -g pane-focus-in 'run-shell -b "a agent tmux mark-read -t #{pane_id}"'
```

The `-b` option runs `a agent tmux mark-read` in the background so a focus transition does not wait for the disk update. Tmux marks an unread stopped session only when it has no read timestamp, so revisiting a pane does not refresh it. Without the hook, the TUI's focus action still marks the session read.

## Status bar action

`a agent list --tmux` prints the highest-priority pending user action across sessions, or nothing when there is no action to show.

Actions are prioritized as `failed`, `crit`, `body`, configured user status, `allow`, then `ask`. Ties go to the session with the oldest update.

Add it to a tmux status line:

```tmux
set -g status-right '#(a agent list --tmux)'
```

## tmux-resurrect

tmux-resurrect does not preserve tmux pane user options. Its post-save and post-restore hooks can save and reapply armyknife's session association and the metadata needed to reconstruct the session tree and launch engine:

```tmux
set -g @resurrect-hook-post-save-all '$HOME/.cargo/bin/a agent tmux resurrect save'
set -g @resurrect-hook-post-restore-all '$HOME/.cargo/bin/a agent tmux resurrect restore'
```

Use `$HOME` instead of `~` in these option values because tmux escapes a leading tilde before tmux-resurrect evaluates the hook.

Restore reattaches session IDs to restored panes and does not start agent processes. If a saved pane is missing but its tmux session, session record, and working directory still exist, armyknife creates a `restore-<session_id>` window for it. If a pane is restored but its session record is missing, armyknife rebuilds the record as paused. An existing nonterminal record whose pane has no live agent process is also marked paused; resume these sessions from the TUI, watch-web, or their pane. The engine comes from the session record, then from the session ID (UUIDv7 is Codex, UUIDv4 is Claude), then from the saved state file. When none of them tells the engine, save leaves the pane out of the state file, so restore does not reattach it. For a state-file entry with no known engine and no session record, restore only reapplies the session-ID option and logs a warning. If a required tmux session or working directory is unavailable, restoration skips that pane and logs a warning. If the session database cannot be read, restore only reapplies the pane's session-ID option and logs a warning.

## Paused-pane marker

For prompt renderers, armyknife maintains a marker file while a pane's session is paused. Its path uses the current temporary directory and user name to avoid collisions on hosts where multiple users share `/tmp`:

```sh
test -e "${TMPDIR:-/tmp}/armyknife-cc-paused-${USER:-unknown}-${TMUX_PANE}"
```

The marker is removed for every other session state. `a agent tmux pane-has-paused <pane_id>` is available for manual inspection; prompt renderers can read the file directly to avoid a tmux command on each prompt render.
