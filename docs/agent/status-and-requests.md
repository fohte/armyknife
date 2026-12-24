# Session status and user requests

Use session status to tell the user what is needed next, and use todos or proposals when a request should remain visible in the watch-web conversation. In status notes and request text, write identifiers in the [reference notation](references.md).

## Session status

Configure status names under `agent.statuses`, then set one from a tracked Claude Code or Codex session:

```yaml
agent:
  statuses:
    needs_review: { state: user }
    waiting_for_ci: { state: waiting }
    finished: { state: done }
```

```sh
a agent status set waiting_for_ci "Waiting for the checks to finish"
```

The `user` state marks a turn for the user and appears as an action label. Use `waiting` when an external event or another session must finish, and `done` when the work is complete. Status names are configuration-defined; `a agent status set --help` describes the command, and [the configuration schema](../config-schema.json) lists the supported settings.

Status names saved on existing sessions resolve to `user` when they are absent from `agent.statuses`. Include names used by existing session records when updating this configuration so waiting or done statuses do not become user-action statuses.

The note must be one line. A status remains visible through the Stop event and is cleared when the main thread resumes work, normally on the next human prompt or tool use. Peer messages and task notifications preserve it when their turn ends without tool use. Subagent activity, resuming a session, compaction (including idle compaction), a model switch, and notifications do not clear it. A Codex subagent thread shares the root session record, so setting status from that thread succeeds without changing the root session's status.

### Wait targets

A status whose state is `waiting` can name what it waits for, and armyknife then resumes the session by itself:

```sh
a agent status set waiting_for_ci "Rebase once the dependency lands" --until example-org/sample#123 --until tq-1234
```

| Flag               | Target       | Settles when       |
| ------------------ | ------------ | ------------------ |
| `--until`          | Pull request | Merged             |
| `--until`          | Issue        | Closed             |
| `--until`          | tq task      | Completed          |
| `--until-approved` | Pull request | Approved or merged |

A target is written as `owner/repo#123`, a GitHub pull request or issue URL, or `tq-<number>`; `--until-approved` takes pull requests only. A pull request counts as approved when GitHub's review decision is approved. Where no review decision exists, only reviews from users with write access are read: it counts when a user other than a bot approved it and no review still requests changes.

A pull request wait also ends when a user with write access requests changes after the wait was registered. This applies to every `--until-approved` target, but to an `--until` target only when the waiting session created or updated the pull request with `a ai pr-draft submit`, or from one of its drafts in watch-web. A request made before registration does not end the wait, as it stays on the pull request even once addressed; the command lists the pull requests that have one, so that it can be addressed instead of waited on.

The command fails without saving the status when a target cannot be read, every target has already settled, or a pull request was closed without merging. It also says when an unanswered proposal or an open todo will keep the session listed as needing attention.

[Sweep](sweep.md) resumes the session once every target has settled, or as soon as one needs a decision: a pull request closed without merging, a target that no longer exists, or changes requested as described above. The message gives each target's outcome and repeats the note. Only a stopped or paused session is resumed, and an archived one is not. This needs the sweep [resident process](sweep.md#resident-process) or a one-shot `a agent sweep`. The resumed turn clears the status even if it uses no tool; a status set during that turn stays.

A session with targets is not closed when its own pull request merges, whether by sweep, `a gh pr-merge` or watch-web's Merge button.

The title and state of each target are saved when the wait is set and refreshed by sweep's [wait checks](sweep.md#resident-process), keeping what was last known of a target that cannot be read. The watch-web session list returns them while the session is stopped on the wait. Agents are not given them, neither by `a agent peer list` nor in the message that resumes a session.

### Stop hook instruction

`agent.stop_hook_instruction` can return a reminder when a Stop event has no recognized stop reason and at least one status name is configured. For example, the instruction can ask the agent to summarize its result and set an appropriate status before stopping.

The hook does not block when the session already has a status, pending work or agent requests, a pending permission or user question, or a paused state. A permission request or question denied from watch-web or by timeout is no longer pending. It blocks a Stop event at most once: the follow-up event has `stop_hook_active` set and is not blocked again. When it blocks, the session stays running, and that Stop event does not send Stop-related notifications or schedule auto-compaction. See [the configuration schema](../config-schema.json) for the configuration key definition.

## Todos

Use a todo for one concrete task the user needs to do. Pipe JSON to `a agent todo add`:

```sh
cat <<'JSON' | a agent todo add
{
  "title": "Review the generated report",
  "detail": "Check that the summary covers the requested sections.",
  "folded": true
}
JSON
```

Set `folded` when the user should return to the task later. watch-web lists such a todo last among its session's items in the pending list above the reply field, marked `later`; one added with `folded` reads `later · set by the session`. The user can complete or reject it there; resolved and withdrawn cards remain in the conversation with their final state. An agent can edit or withdraw its own pending todo with `a agent todo edit` or `a agent todo withdraw`. Withdrawal does not send a message to the session.

## Proposals

Use a proposal when the user needs to choose between options. Pipe a JSON object to `a agent proposal add`; see `a agent proposal add --help` for the accepted shape and constraints.

```sh
cat <<'JSON' | a agent proposal add
{
  "title": "Choose a retry policy",
  "summary": "Balance recovery time with repeated requests.",
  "options": [
    { "label": "Retry quickly", "pros": ["Recovers sooner"] },
    { "label": "Wait longer", "pros": ["Reduces repeated requests"], "recommended": true }
  ]
}
JSON
```

The user can answer a proposal in watch-web. An agent can edit or withdraw its own proposal while it is pending. A withdrawn or answered proposal cannot be edited. Use `a agent proposal get` to read one by session and sequence number.

Pending todos and unanswered proposals remain visible in the conversation and count as known Stop reasons, so they do not trigger the Stop hook instruction. For delegated sessions, forwarding behavior and its fallback are described in [session delegation](delegation.md).

## Link to a message

From a tracked session, create a Markdown link to the latest assistant message, or select the latest user message with `--user-message`:

```sh
a agent message link
a agent message link --user-message
```

The link uses watch-web's message ID and a relative URL, so it can be included in a todo or proposal without embedding a host name. The command fails if the selected message type has no message in the session transcript. Run `a agent message link --help` for the current command help.
