# Agent work types

A work type labels the workflow skill associated with an agent session. It is also used to show a marker in the session views and can provide per-kind launch defaults when `--type` is not used. See [agent profiles](profiles.md) for launch setting resolution.

## Assigning a work type

Pass `--kind <skill>` to `a agent new` to set the session's initial work type. The value is the exact skill name. This assignment is pinned for the session, so later hook events do not replace it.

Without `--kind`, hooks can record a configured skill used by the main thread. Claude Code work types are detected from a leading `/skill` prompt or a `Skill` tool invocation. Codex work types are detected from a `$skill` prompt or a shell command that references the skill's `SKILL.md` file. Calls from subagents do not change the parent session's work type. Only names configured in `agent.work_types` are recognized by automatic detection.

`--kind` and `agent.work_types` have separate roles: `--kind` records the session label, while `agent.work_types` maps names to display settings and enables automatic detection. Without `--type`, a matching `agent.launch_profiles` entry can also use the same `--kind` value for launch defaults; see [agent profiles](profiles.md).

## Display settings

Configure display metadata under the exact skill name. For example:

```yaml
agent:
  work_types:
    sample-workflow:
      icon: '◇'
      color: cyan
      nav_label: Sample workflows
```

A matching entry controls the work type marker in [`a agent watch`](watch.md) and the pane marker in [tmux integration](tmux.md). In watch, `work_type_fallback` can provide a marker only for sessions with no recorded work type. An unconfigured recorded name remains blank and does not use the fallback.

In [`a agent watch-web`](watch-web.md), `nav_label` adds a navigation section containing non-ended sessions with that work type. Entries without a label do not add a section. The accepted icon and color formats are defined in [`docs/config-schema.json`](../config-schema.json); use that schema as the source of truth rather than copying its value list here.
