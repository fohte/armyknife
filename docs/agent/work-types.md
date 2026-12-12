# Agent work types

A work type labels the workflow for an agent session. `--kind <name>` records the supplied name as the session's initial work type. A matching configured work type controls its display metadata and can provide per-kind launch defaults when `--type` is not used. See [agent profiles](profiles.md) for launch setting resolution.

## Assigning a work type

Pass `--kind <name>` to `a agent new` to set the session's initial work type. The value is recorded as supplied and does not need to match a configured work type. This assignment is pinned for the session, so later hook events do not replace it.

Without `--kind`, hooks can record a configured skill used by the main thread. Claude Code work types are detected from a leading `/skill` prompt or a `Skill` tool invocation. Codex work types are detected from a `$skill` prompt or a shell command that references the skill's `SKILL.md` file. Calls from subagents do not change the parent session's work type. Automatic detection recognizes only names in the work types effective for the session's repository.

`--kind` and `agent.work_types` have separate roles: `--kind` records the session label, while `agent.work_types` maps configured names to display settings and enables automatic detection. Without `--type`, a matching `agent.launch_profiles` entry can also use the same `--kind` value for launch defaults; see [agent profiles](profiles.md).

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

In [`a agent watch-web`](watch-web.md), each session's `nav_label` is resolved from the work type effective for its repository. Non-ended sessions with the same resolved label share one navigation heading, including sessions from different repositories that resolve to the same label. Entries without a label do not add a heading. The accepted icon and color formats are defined in [`docs/config-schema.json`](../config-schema.json); use that schema as the source of truth rather than copying its value list here.

## Repository-specific work types

Add entries under `repos.<owner/repo>.agent.work_types` to configure work types for one GitHub repository:

```yaml
repos:
  example-org/example-repo:
    agent:
      work_types:
        sample-role:
          icon: 'R'
          color: cyan
          nav_label: Example roles
```

The repository key is matched case-insensitively. A session's repository is resolved from its working directory, including linked worktrees and subdirectories. A repository-specific entry applies only to that repository; other repositories use global work types. When a repository and global configuration define the same name, the repository entry replaces the entire global entry rather than merging individual fields.
