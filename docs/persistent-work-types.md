# Persistent work types

Set `agent.work_types.<skill-name>.persistent: true` to keep a configured work type as a Claude Code session's ongoing role and inject the current `SKILL.md` through hooks. The work type remains `Session.work_type`; this setting does not create a second role field.

```yaml
agent:
  work_types:
    sample-role:
      icon: '◇'
      color: cyan
      persistent: true
```

The latest resolved skill text is placed in the main session context at eligible hook events. This guarantees delivery to context when the hook completes; it does not guarantee that the model follows the instructions.

## When injection happens

- The first eligible hook after the session acquires a persistent work type.
- `SessionStart` with `startup`, `clear`, `fork`, or `compact` source.
- `SessionStart(resume)` when the stored version is missing from context or the skill changed.
- `UserPromptSubmit` and `PostToolUse` when the skill version changed, context is missing, the role changed, or another part is pending.
- The next resume after armyknife's automatic compaction. The compaction worker clears the context-present marker when it marks the session Paused.

The hook hashes the skill file on each eligible event. It emits no skill text when the stored version is still present and no delivery is pending. A native main-thread invocation of the role's own skill records that version as present without duplicating its contents.

Skill detection does not replace a persistent work type with a temporary skill. A configured non-persistent work type can still transition to a persistent one. Moving away from a delivered persistent role emits a short end-of-role notice; removing `persistent: true` while keeping the same work type clears its state silently. Subagent skill calls do not change the main session role and subagents never receive persistent skill content.

## Resolution and rendering

For a Claude session, the hook checks these locations in order:

1. `$CLAUDE_CONFIG_DIR/skills/<skill-name>/SKILL.md`, or `~/.claude/skills/<skill-name>/SKILL.md` when `CLAUDE_CONFIG_DIR` is unset.
2. `.claude/skills/<skill-name>/SKILL.md` from the session cwd upward to the worktree root, nearest first.
3. For a linked worktree whose root has no `.claude/skills` directory, the main checkout's `.claude/skills/<skill-name>/SKILL.md`.

The hook strips YAML frontmatter, substitutes `${CLAUDE_SKILL_DIR}` and `${CLAUDE_SESSION_ID}`, and leaves all other placeholders and `!` dynamic context literal. Supporting files are not injected and commands in a skill are never run. The version is the SHA-256 hash of the original file bytes and resolved skill directory.

Each hook context is kept below 9,500 UTF-16 code units, including other context already present in that output. Larger skills are split at line boundaries into numbered parts. One part is delivered on each eligible event until delivery completes. If the file changes mid-delivery, delivery restarts from the new version.

## Inspecting state

The `sessions.data` JSON in armyknife's session database stores `persistent_skill` with the skill name, resolved path, version in context, injection time, pending part progress, and last error. The default database is `~/.cache/armyknife/cc/sessions/sessions.db`; `XDG_CACHE_HOME` can change the cache root.

```sh
sqlite3 "$HOME/.cache/armyknife/cc/sessions/sessions.db" \
  "select json_extract(data, '$.persistent_skill') from sessions where session_id = '<session-id>';"
```

Tracing records `agent.persistent_skill.injected`, `agent.persistent_skill.native_invocation_recorded`, and resolve/render errors with session, skill, version, reason, part, count, and context size where applicable.

## Limits

- Claude Code only. Codex work types retain their existing behavior. Skill resolution, hook output, size limits, and compaction signals are kept engine-specific for future support.
- Managed, plugin, nested-qualified, and `--add-dir` skills are unsupported. An unsupported or missing skill records an error and emits no skill text.
- Claude Code may re-attach its own captured copy of an invoked skill after compaction. That copy can be stale and can appear alongside this injection once per compaction.
- Chunked delivery takes multiple eligible events. A hook killed by its timeout can lose its context after armyknife has already saved delivery state.
- Subagent `SessionStart` exclusion relies on Claude Code providing `agent_id` for that event.
- A resolve or read error is recorded without output; the previously delivered version remains recorded.
