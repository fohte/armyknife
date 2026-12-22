# Agent work types

A work type labels the workflow for an agent session. `--kind <name>` records the supplied name as the session's initial work type. A matching configured work type controls its display metadata and can provide per-kind launch defaults when `--type` is not used. See [agent profiles](profiles.md) for launch setting resolution.

## Assigning a work type

Pass `--kind <name>` to `a agent new` to set the session's initial work type. The value is recorded as supplied and does not need to match a configured work type. This assignment is pinned for the session, so later hook events do not replace it.

Without `--kind`, hooks can record a configured skill used by the main thread. Claude Code work types are detected from a leading `/skill` prompt or a `Skill` tool invocation. Codex work types are detected from a `$skill` prompt or a shell command that references the skill's `SKILL.md` file. Calls from subagents do not change the parent session's work type. Automatic detection recognizes only names in the work types effective for the session's repository. A work type with `persistent: true` is not replaced by automatic detection in either engine.

`--kind` and `agent.work_types` have separate roles: `--kind` records the session label, while `agent.work_types` maps configured names to display settings and enables automatic detection. Without `--type`, a matching `agent.launch_profiles` entry can also use the same `--kind` value for launch defaults; see [agent profiles](profiles.md).

## Display settings

Configure display metadata under the exact skill name. For example:

```yaml
agent:
  work_types:
    sample-workflow:
      icon: book
      color: [200, 180, 120]
      nav_label: Sample workflows
  work_type_fallback:
    icon: ellipsis
    color: dark_gray
```

A matching entry controls the work type marker in [`a agent watch`](watch.md), the pane marker in [tmux integration](tmux.md), and the icon on [`a agent watch-web`](watch-web.md) session rows. `agent.work_type_fallback` provides the marker for a session without a work type, or whose work type is not configured or has an invalid icon name. Without a usable fallback, no marker is shown.

`icon` is a [Codicon](https://microsoft.github.io/vscode-codicons/dist/codicon.html) name. The TUI and tmux draw the matching [Nerd Fonts](https://www.nerdfonts.com/) glyph, so the terminal needs a Nerd Font; watch-web draws the Codicons web font. Only the names listed in [`docs/config-schema.json`](../config-schema.json) can be drawn, and loading the configuration logs a warning about any other name. Watch-web applies `color` when it is an RGB value and shows other colors in gray.

In [`a agent watch-web`](watch-web.md), each session's `nav_label` comes from the work type effective for its repository. Non-ended sessions with the same resolved label share a navigation section, including sessions from different repositories. Entries without a label do not add a section. The accepted color formats are also defined in the schema.

## Repository-specific work types

Add entries under `repos.<owner/repo>.agent.work_types` to configure work types for one GitHub repository:

```yaml
repos:
  example-org/example-repo:
    agent:
      work_types:
        sample-role:
          icon: organization
          color: cyan
          nav_label: Example roles
```

The repository key is matched case-insensitively. A session's repository is resolved from its working directory, including linked worktrees and subdirectories. A repository-specific entry applies only to that repository; other repositories use global work types. When a repository and global configuration define the same name, the repository entry replaces the entire global entry rather than merging individual fields.

## Persistent work types

Set `agent.work_types.<skill-name>.persistent: true` to keep the configured work type as the session's ongoing role. `Session.work_type` remains the single role field; this setting does not create a second role. Persistent role pinning applies to Claude Code and Codex, while skill-content injection currently applies only to Claude Code.

For example:

```yaml
agent:
  work_types:
    sample-role:
      icon: book
      color: cyan
      persistent: true
```

### Shared role and delivery model

`Session.work_type` is the role field for both Claude Code and Codex. A configured persistent work type is not replaced when automatic detection sees another skill. A configured non-persistent work type can still transition to a persistent one. A native main-thread invocation of the current role's skill records the role as current without duplicating its contents. Subagent skill calls do not change the main session role.

The Claude Code content-delivery path fingerprints `SKILL.md` from its bytes and resolved directory, then compares that version with saved session state. The directory path is part of this SHA-256-based fingerprint, so it does not match a file-only checksum from `sha256sum`. When the version is absent from context or has changed, the hook delivers the skill in numbered, line-aligned parts. The `persistent_skill` state records the skill name and path, version and skill known to be in context, injection time, part progress, and the last error. Codex shares role persistence but does not use this content-delivery state.

### Claude Code behavior

The hook removes YAML frontmatter, substitutes `${CLAUDE_SKILL_DIR}` and `${CLAUDE_SESSION_ID}`, and leaves other placeholders and `!` dynamic context unchanged. Supporting files are not injected and commands in a skill are never run. Injection targets the main session context; delivery on a completed hook does not guarantee that the model follows the instructions.

Unless a native invocation already loaded the role skill, the first eligible hook after the session acquires a persistent work type delivers it. Later delivery occurs on `SessionStart` with `startup`, `clear`, `fork`, or `compact` source; on `SessionStart(resume)` when the stored version is absent from context, the skill changed, or a part is pending; and on `UserPromptSubmit` or `PostToolUse` when the version changed, context is missing, the role changed, or another part is pending. Armyknife clears the context-present marker when it starts automatic compaction, so the next resume injects the current skill again. Rewind and resume through a temporary session ID also cause the skill to be injected again.

When the role changes after its contents were delivered, the hook adds a short end-of-role notice. Removing `persistent: true` while keeping the same work type clears its delivery state without adding a notice.

For a Claude Code session, the hook searches these locations in order:

1. `$CLAUDE_CONFIG_DIR/skills/<skill-name>/SKILL.md`, or `~/.claude/skills/<skill-name>/SKILL.md` when `CLAUDE_CONFIG_DIR` is unset.
2. `.claude/skills/<skill-name>/SKILL.md` from the session cwd upward to the worktree root, nearest first.
3. For a linked worktree whose root has no `.claude/skills` directory, the main checkout's `.claude/skills/<skill-name>/SKILL.md`.

Skill names must be non-empty and contain only ASCII letters, digits, hyphens, or underscores. Qualified names and names containing other characters are unsupported.

The complete hook context stays below 10,000 UTF-16 code units, including other content in the same output. Parts end at line boundaries; a single line that cannot fit within the available space prevents injection.

### Changing a running session

Use `a agent work-type set <name> [--session <id>]` to assign an existing session a configured work type, or `a agent work-type clear [--session <id>]` to remove it. Without `--session`, the command targets the calling session. `set` accepts only work types effective for that session's repository, including repository-specific entries. Both commands update only the recorded work type and its pin; they do not message or signal the session. The next eligible hook applies the change, and a paused session applies it at `SessionStart(resume)`. Hook-driven tmux markers refresh at that time.

Inspect the role and injection state with `a agent work-type show [--session <id>]`. Use `--json` to print one object with snake_case keys. The output includes the currently resolved `SKILL.md` path and version, the version and skill name recorded in context, injection time, pending part progress, and any current resolution error or recorded error for the current role. `show` resolves the skill using its own process environment: a non-empty `CLAUDE_CONFIG_DIR`, otherwise the home directory's `.claude` directory, followed by the session repository paths. It does not resolve a skill for Codex sessions.

The `status` field is derived from the work type and saved injection state:

- `not_persistent`: no persistent work type and no saved delivery state
- `ending`: saved state remains when the work type is absent or is not configured as persistent
- `unsupported_engine`: a persistent work type is assigned to Codex
- `error`: the current skill resolution failed or the saved state for the current role has an error
- `delivering`: parts remain for the role recorded in the saved state
- `pending`: the current role or resolved version differs from what is recorded in context. A role change is pending even when delivery progress from the previous role remains.
- `applied`: the current role and version are recorded in context

The hook clears an `ending` state on its next eligible run. A configured non-persistent work type is reported with `persistent: false`; an absent or unconfigured work type has `persistent: null`.

### Codex integration

Codex keeps the persistent `Session.work_type` role when another configured skill is detected, but armyknife does not currently resolve or inject its `SKILL.md` contents. Codex hooks can return `additionalContext` for `SessionStart`, `UserPromptSubmit`, and `PostToolUse`; `SessionStart` reports `source=resume` and `source=compact` among its start sources. A matching `SessionStart` hook runs before the next model request after compaction. The `additionalContextLimit` handler setting has a default threshold of about 2,500 tokens; oversized output is stored on disk and replaced by a shorter preview. These Codex hook capabilities are not currently used for persistent skill injection. See the [Codex hooks documentation](https://developers.openai.com/codex/hooks/).

Codex discovers project skills from `.agents/skills` in directories from the current working directory up to the repository root, and user skills from `~/.agents/skills` and `~/.codex/skills`. This describes Codex's skill lookup roots; it does not enable injection by armyknife. See [Build skills](https://developers.openai.com/codex/skills/) for Codex's discovery behavior.

### Limits and state

- Managed, plugin, nested-qualified, and `--add-dir` skills are unsupported. A missing or unsupported skill records an error and emits no skill text.
- Claude Code may re-attach its own captured copy of an invoked skill after compaction. That copy can be stale and can appear alongside this injection once per compaction.
- Chunked delivery takes multiple eligible events. If a hook times out after saving delivery progress, the current context may not contain the saved part.
- Subagent `SessionStart` exclusion relies on Claude Code providing `agent_id` for that event.
- A resolve or read error is recorded without output. Startup, clear, fork, and compact events clear the prior context-present and delivery markers when resolution fails; resume keeps the prior markers because its context may still contain the skill.

The default session database is `~/.cache/armyknife/cc/sessions/sessions.db`; `XDG_CACHE_HOME` can change the cache root. To inspect the state for a fictional session:

```sh
sqlite3 "$HOME/.cache/armyknife/cc/sessions/sessions.db" \
  "select json_extract(data, '$.persistent_skill') from sessions where session_id = 'sample-session';"
```

Tracing records `agent.persistent_skill.injected`, `agent.persistent_skill.native_invocation_recorded`, `agent.persistent_skill.role_ended`, and `agent.persistent_skill.state_cleared`. Resolve and render failures are recorded with the session, skill, version where available, failure reason, and delivery details where applicable.
