# Vibe mode

Vibe mode records whether a session is allowed to follow its autonomous workflow. A session marker and repository permission are separate checks: enabling the marker alone does not authorize vibe-gated actions.

## Allow vibe mode for a repository

Repository permission defaults to disabled. An organization setting provides the default for its repositories, and an explicit repository setting overrides it:

```yaml
orgs:
  example-org:
    vibe: true
repos:
  example-org/example-repo:
    vibe: false
```

This example allows repositories in `example-org` except `example-repo`. See [the configuration schema](../config-schema.json) for the setting definitions.

## Enable and inspect a session marker

Run these commands from a tracked session:

```sh
a agent vibe on
a agent vibe status
```

`a agent vibe status` succeeds when this session has its own marker or valid inheritance from an enabled ancestor. It reports session state only; it does not check whether the current repository allows vibe mode. A gated operation checks both the session marker and the target repository's permission.

Hooks and skills can branch on the command's exit status:

```sh
if a agent vibe status >/dev/null 2>&1; then
  echo "Vibe mode is enabled for this session."
else
  echo "Vibe mode is not enabled for this session."
fi
```

Use `a config get repo.vibe` to inspect the effective permission for the current repository. The optional `agent.vibe_marker` setting controls how vibe-enabled and inherited sessions appear in the `a agent watch` TASKS tree; inherited markers are dimmed. Its `icon` is a Codicon name, as for [work types](work-types.md#display-settings). See the [configuration schema](../config-schema.json).

The session can also enable its marker when its main-thread prompt starts with `/enable-vibe-coding` in Claude Code or `$enable-vibe-coding` in Codex. This does not bypass repository permission checks.

Watch-web's `POST /api/sessions` accepts `"vibe": true` to start a new session with its marker already on before the first message is processed. The request is rejected unless the directory's repository can be identified and allows vibe mode, and a Codex launch fails when the Codex app-server is unreachable. No notice is sent to the session. This is deliberately unavailable as a CLI flag or environment variable, which an agent could set itself.

## Inheritance

A child launched with `a agent new` while its caller's effective vibe mode is enabled is marked as eligible to inherit it. The child is not given a copy of the caller's explicit marker: inheritance remains active only while a recorded ancestor is still enabled. Turning the ancestor off therefore removes the child's inherited status unless the child enabled itself.

Use `a agent vibe grant <session-id>` to grant inheritance to an existing descendant, including one launched before an ancestor was enabled. The caller must have effective vibe mode, and the target must be its descendant. `a agent peer adopt` resets the adopted session's inheritance eligibility according to the adopting session's effective mode; see [session delegation](delegation.md) for adoption and peer commands.

`a agent vibe off` clears only the calling session's explicit marker. If an enabled ancestor still grants inheritance, vibe mode remains effective for that session.

`a agent peer detach` also clears the child's `launched_with_vibe` marker along with its recorded ancestor chain, ending inherited vibe from the former parent. See [delegation.md](delegation.md) for peer operations.

## Vibe-gated operations

These operations require both an enabled session marker and repository permission:

- `a ai pr-draft submit --no-review` skips draft approval checks.
- `a agent new --vibe` is a gate, not a switch that turns vibe on: it requires the caller's effective vibe and permission for the target repository, or the launch fails. The caller's effective vibe marks a child launched by `a agent new` as eligible to inherit vibe, even when `--vibe` is omitted; inheritance remains active only while an ancestor is enabled.
- `a gh pr-review reply push <pr-number> --no-review` skips editor approval for review replies.
- `a gh pr-merge` allows a merge from inside an agent session.

Use each command's `--help` output for its full command behavior and options. Watch-web also allows the user to toggle a session marker; turning it on requires an identifiable repository that allows vibe mode and queues a notice to the session. See [the session status and requests guide](status-and-requests.md) for other watch-web requests.
