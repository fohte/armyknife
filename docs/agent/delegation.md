# Agent delegation

`a agent new` can start a child session with a recorded link to its caller. Use `a agent peer` to inspect that relationship, send messages between sessions, and forward requests that need the parent’s attention.

## Parent and child sessions

When `a agent new` resolves a tracked caller session, the new session records its full ancestor chain, with its direct parent last. This lets armyknife identify direct children even when several sessions share a working directory. From a shell in the caller's tracked tmux pane, use `a agent peer me` to get the parent ID explicitly:

```sh
parent_id=$(a agent peer me | jq -r '.[0].session_id')
a agent new --parent-session-id "$parent_id" --child-launch deny --prompt "Summarize the example report"
```

`--child-launch` defaults to `allow`. A tracked session launched with `--child-launch deny` cannot run `a agent new`; the guard does not apply to callers without a tracked session ID, such as a normal shell. This restriction is also required for request forwarding described below. Run `a agent new --help` for all launch options.

Use `a agent peer parent` to find the direct parent and `a agent peer children` to find direct children. The parent lookup includes an archived parent until it has ended. `a agent peer list` lists tracked sessions, including sessions that are not related to the caller; `-R <text>` filters by substring in each session's recorded cwd. Use `a agent peer me` from a session’s tmux pane when a command needs to identify the session running in that pane; it resolves from tmux pane metadata rather than the shell’s environment.

For a tracked Claude Code session, `name: null` means no running Claude Code process has registered it, which can happen after `a agent sweep` pauses the session; an empty `peer list` result means the query found no tracked peer. Use `session_id` with armyknife commands and a current peer name with Claude Code’s `SendMessage` tool. A resumed Claude Code session gets a new peer name. Codex sessions do not have a Claude Code peer name.

Use `a agent peer adopt <session_id>` to attach an existing tracked session as a direct child. Adoption is refused for an ended target, if it would create a cycle, or if the target already has a living parent; pass `--force` only when intentionally replacing that relationship. Use `a agent peer detach <session_id>` to remove a direct child’s parent link. Detaching removes its entire recorded ancestor chain, so it no longer reports to the former parent. Descendant sessions keep their own recorded chains.

Use `a agent peer wake <session_id>` for a paused or archived, non-ended Claude Code peer whose name is `null`. It resumes the peer and returns its newly registered name. Unlike `a agent resume`, it does not replace the caller’s process; `a agent resume` runs in the target pane and replaces that pane’s process. `peer wake` restarts a paused peer in its recorded pane only when that pane still records the peer’s session ID. When the pane is missing, records another session ID or none (a restarted tmux server reuses pane IDs), or an archived peer is no longer paused, it leaves that pane alone and opens a new window using the configured resume layout. A Codex session has no peer name to return. For the exact flags and current command syntax, run `a agent peer --help` and the relevant subcommand’s `--help`.

Session close behavior, including how child sessions are handled, is documented in [sessions.md](sessions.md).

## Send a message to a peer

Use `a agent peer notify --parent --message "..."` to send a user message to the direct parent. Pass a session ID instead of `--parent` to address another tracked session:

```sh
a agent peer notify --parent --message "The delegated task is complete."
a agent peer notify sample-session --message "Please review the generated report."
```

Claude Code messages go through its peer messaging socket. Codex messages are delivered through its persistent app-server, which steers an active turn or starts a new turn when the thread is idle. armyknife resumes a paused peer before delivery and refuses to message an ended session.

When armyknife resolves the sender session ID, it wraps the message in a `<peer-message>` envelope; a tracked sender adds its engine to the envelope. If no sender ID resolves, the message is sent without an envelope. Retryable delivery failures use the shared undelivered-message queue described in [background tasks](background-tasks.md), and the command succeeds once a failure is saved. A rewind moves the saved messages of the session it replaces to the replacement, and a message sent to the replaced session afterwards is saved for the replacement. `a agent sweep` starts redelivery for sessions with undelivered work from the previous 24 hours and retries each selected session's full queue; see [sweep](sweep.md#resident-process) for when. Older peer notifications may also be sent during a sweep; a session resume also retries all saved messages. If saving a retryable failure also fails, the command exits non-zero with an error that includes both causes. A destination without a Claude Code messaging socket, as in older Claude Code versions, fails with an explicit permanent error. If delivery was uncertain, the recipient may see a message twice.

## Forward requests to the parent

Here, a `delegated session` means a tracked child launched with `--child-launch deny` and a recorded direct parent. Set `agent.delegated_request_notification` to forward requests from a delegated session to its parent when that parent is available and has not ended. The template receives `{session_id}` and `{request}`; the latter contains the request type and the original request data.

The setting forwards todos and proposals instead of recording them in the child session. For questions, the Claude Code `AskUserQuestion` tool and Codex `request_user_input_async` call are intercepted before execution. After a successful forward, the child is told to wait for the parent’s response and end its turn. If forwarding is unavailable because the setting is omitted, the parent is unavailable, or delivery fails, todo and proposal requests are recorded for the user in the child session and question tools proceed normally.

Use [status-and-requests.md](status-and-requests.md) for creating and resolving todos and proposals, setting session status, and linking to messages. Vibe inheritance follows the recorded parent chain; see [vibe-mode.md](vibe-mode.md).

## Notify the parent about session events

The unreported-stop and failed-stop templates apply to delegated sessions as defined above. The merge template follows a separate worktree-cleanup condition. Each template is optional; an omitted template disables its notification. Notifications use the peer delivery path, so a paused recipient may be resumed.

| Setting                        | When it is sent                                                                                                                                                                                                                                                        | Template values                  |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------- |
| `merge_notification`           | After a successfully removed worktree is confirmed to have a merged PR and a child session was tracked in that worktree. The PR URL must still be resolvable. Delivery failures do not prevent worktree removal.                                                       | `{branch}`, `{pr_url}`           |
| `unreported_stop_notification` | When a delegated child stops without having sent its parent a peer message newer than both its previous completed Stop check and the latest delivered message from its direct parent. [When it is sent](#unreported-stop-timing) depends on what the child stopped on. | `{session_id}`, `{last_message}` |
| `failed_stop_notification`     | When a delegated turn fails: Claude Code’s `StopFailure` event or a failed Codex turn detected by sweep.                                                                                                                                                               | `{session_id}`, `{error}`        |

For example, these templates keep each event distinct in the parent’s conversation:

```yaml
agent:
  merge_notification: 'Merged {branch}: {pr_url}'
  unreported_stop_notification: |
    <delegate-update>
    Session: {session_id}
    Last message: {last_message}
    </delegate-update>
  failed_stop_notification: |
    <delegate-failure>
    Session: {session_id}
    Error: {error}
    </delegate-failure>
  delegated_request_notification: |
    <delegated-request>
    Session: {session_id}
    Request: {request}
    </delegated-request>
```

The merge notification is triggered by the worktree cleanup paths after they confirm the branch PR is merged. The unreported-stop check avoids repeating a report when the child has already sent a newer peer message. When a failure notification is sent, armyknife clears any deferred unreported-stop report for that failure to avoid a second notification.

See [background-tasks.md](background-tasks.md) for background task lifecycle and output.

For complete configuration definitions, see [`config-schema.json`](../config-schema.json).

### Unreported stop timing

The first matching row applies. The last activity is the later of the Stop and the child's last message to its parent.

| State of the stopped child                                                                              | Notification                          |
| ------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| Its agent status resolves to `done`                                                                     | None, and any deferred one is cleared |
| A crit or draft review is open, or a [wait target](status-and-requests.md#wait-targets) has not settled | None while this lasts                 |
| A background command, including `a agent bg run`, or a subagent is pending                              | 2 hours after the last activity       |
| Only other background or scheduled work, such as a monitor or a session cron, is pending                | 30 minutes after the last activity    |
| Anything else, including a status set without wait targets                                              | At the Stop                           |

`a agent sweep` sends the delayed ones. The sweep daemon looks at a waiting child again every 30 minutes, so a child that stays stopped after its wait ends is reported at the next look. Once pending work is no longer on record, the child is due 30 minutes after the last activity. A Stop that the Stop hook blocks is not checked.

## Return Codex subagent results

Codex does not provide Claude Code’s peer messaging path for native subagents. Register armyknife’s handler under Codex’s `SubagentStop` hook to queue a finished child turn for its direct parent:

```json
{
  "hooks": {
    "SubagentStop": [
      {
        "hooks": [
          { "type": "command", "command": "a agent hook codex-subagent-stop" }
        ]
      }
    ]
  }
}
```

The hook starts a detached worker that waits for the specific child turn to finish, then queues its result for the parent thread. Codex starts that queued item after the parent becomes idle; it does not interrupt an active parent turn or wake armyknife’s `wait_agent`. The queued result identifies the child thread and turn and includes the final answer or failure reason. Long answers may be shortened, with a note to inspect the child turn for the complete result.

If the child turn is still unresolved when the worker stops checking, a later hook invocation can retry it. Repeated hook invocations for the same completed turn do not queue duplicate results. The parent status check and queue request are separate: if the parent reads the result from its native mailbox first, the queued item may still start an extra turn later. Codex cannot queue input to a parent that is itself a native multi-agent v2 subagent.
