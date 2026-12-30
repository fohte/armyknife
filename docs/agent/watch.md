# Agent Watch (TUI)

`a agent watch` opens a live view of tracked agent sessions and their work progress.

## Session and progress views

The default `TASKS` view lists sessions as a parent/child tree. Use `j` and `k` to move, `h` or Left Arrow to select a parent, and `l` or Right Arrow to show a selected session's descendants. Press `Enter` or `f` to focus the selected session's tmux pane, `r` to resume a paused session, `/` to search, and `?` to show all keys.

`TASKS` rows use `✓` for done, `◐` for a user action, `●` for active work, and `◷` for waiting; unclassified rows use the session status symbol below. Labels for `failed`, `crit`, `body`, `allow`, and `ask`, along with configured user-status labels, appear on a red background. Session tree groups with a pending user action sort first, followed by groups with more recent activity; child rows within a group sort by recent activity. While navigating, the displayed order stays fixed; it is sorted once after a short idle period. Rows also show each session's [work type marker](work-types.md#display-settings), which needs a Nerd Font.

Set `ARMYKNIFE_FOCUS_SESSION` to a child session ID to select its nearest ancestor in the `TASKS` tree and focus the direct child row leading to it in `PROGRESS`. The TUI reads this variable rather than inferring a child from the current pane.

When a session is linked to a tq task, its row shows the task title and number. Task numbers are dimmed when the linked task is unrelated to the selected session's task, and closed task numbers are struck through. Press `t` to open the selected session's linked task. If tq is unavailable, the TUI keeps the last successful task lookup (including the startup cache); local actions such as focus and resume remain available.

When the terminal is wide enough, `TASKS` and `PROGRESS` appear side by side. Press `Tab` to switch focus; on narrow terminals only the focused pane is shown.

`PROGRESS` follows the selected session. When its session is linked to a tq task and tq data is available, the view combines sessions linked to that task, descendant delegates, and only the checklist named exactly `実装`. Project-manager sessions show their own work row. Without a selected task or available checklist data, the view shows the selected session's direct delegates.

The checklist groups planned work and pull requests by batch. Unmatched delegates appear under `チェックリスト外`. Checklist entries without a delegate or pull request remain visible as planned work; batches whose pull requests are all merged start collapsed. An ended delegate without a checklist item is omitted only when it has neither a PR number nor a URL; delegates linked to checklist items are always displayed, even when neither is available. Rows whose pull request lookup is unavailable display `(PR unavailable)`. Use `j` and `k` to select progress rows, `h` and `l` to collapse or expand a group, and `Enter` to toggle a heading or focus a session row. Press `o` on a pull request row to open it in the browser. Press `Esc` or Left Arrow to return focus to `TASKS`.

Progress columns summarize implementation, diff review, PR body, CI, and merge. The marks are `✓` done, `◐` needs user attention, `●` active, `◷` waiting, and `○` not started, unknown, or failed CI.

## Session status symbols

| Symbol | Meaning                                                             |
| ------ | ------------------------------------------------------------------- |
| `●`    | Running                                                             |
| `◐`    | Waiting for user input or a review                                  |
| `◎`    | The main loop is idle while background work or a subagent continues |
| `✱`    | Stopped and not yet read                                            |
| `○`    | Stopped and read                                                    |
| `⏸`    | Paused and resumable                                                |
| `✗`    | Failed                                                              |

For when the unread mark is cleared and how to configure tmux focus handling, see [tmux integration](tmux.md).

## Session titles

Press `e` on a session to edit its title. While editing, `Ctrl+g` asks the installed and authenticated `claude` CLI, or `opencode` as a fallback, to generate a title from the transcript's first user message and latest assistant message. Generation runs in the background and returns to the session list immediately; a generated title is ignored if the session was renamed again before it finished. If manual or automatic generation does not produce a valid title, the current title stays unchanged.

An untitled Claude Code session whose first prompt came from a peer also gets a one-time generated title after its first stop. Existing manual or generated titles are kept.

Run `a agent title set <TITLE>` from a tracked Claude Code or Codex session to set a title from the command line. A blank title restores the automatic title. The TUI, CLI, and watch-web edit the same title, so the latest change wins.

## Cleaning worktrees

Press `c` from `TASKS` to open the clean view. Merged worktrees without active sessions start in `To delete`; other worktrees start in `Kept`. Use `Enter` on a worktree to move it between sections, or select a child session and press `Enter` to focus its pane. Press `y` to confirm cleanup or `n`, `Esc`, or `q` to cancel.

Cleanup runs in a detached process, so closing the TUI does not stop it. The TUI shows progress in its bottom bar while it remains open.

The detached worker does not return output to the terminal; it records `agent.clean.*` events in the shared log under a `run_id`. If the TUI closes, inspect those log entries for the run's progress and completion counts; see [logging](../logging.md) for querying logs.
