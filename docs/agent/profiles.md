# Agent profiles

`a agent new` resolves a launch engine, model, and reasoning effort from either per-kind defaults or a named profile type. These paths are independent: `--type` selects the named-profile path, while `--kind` identifies the session's work type and selects per-kind defaults only when `--type` is omitted.

## Per-kind launch defaults

Without `--type`, an exact `--kind` match in `agent.launch_profiles` can provide an engine and engine-specific model and reasoning defaults. For each value, an explicit command-line flag wins. Otherwise, the engine comes from the matching kind entry, then `agent.default_engine`; model and reasoning effort come from that entry's settings for the selected engine, then from `agent.codex` when the selected engine is Codex. Claude has no global model or reasoning-effort fallback.

If no matching kind entry exists, the global engine is used. An explicit engine can select a different engine's settings under the matching kind entry; values for the other engine are ignored.

Set `agent.default_engine` to change the global fallback, or override it for one launch:

```sh
ARMYKNIFE_AGENT__DEFAULT_ENGINE=codex a agent new --prompt "Inspect the sample parser"
```

```yaml
agent:
  launch_profiles:
    sample-workflow:
      engine: codex
      codex:
        model: sample-model
        reasoning_effort: high
```

Use `a agent new --kind sample-workflow` to launch with these defaults. Run `a agent new --help` for available launch flags and their descriptions.

## Named profile types

Use `agent.profiles` when the same named type should have explicit launch settings independent of the workflow label. Select a profile with `a agent profile use sample-profile`; this writes the selection to the local `zz-agent-profiles.local.yaml` config file. The selection applies to later `a agent new --type` launches.

```yaml
agent:
  active_profile: sample-profile
  profiles:
    sample-profile:
      review-type:
        engine: claude
        model: sample-model
        reasoning_effort: medium
```

Run `a agent new --type review-type --dry-run` to see the effective engine, model, reasoning effort, and where each value came from without launching a session or creating a worktree. Explicit `--engine`, `--model`, and `--reasoning-effort` flags override the matching profile values for that launch. A different engine requires an explicit model. The selected type must resolve a model and reasoning effort from its profile or command-line flags; it does not fall back to `agent.launch_profiles` or `agent.codex`. If `--kind` is also supplied, it still labels the session but does not affect the named type's launch settings.

`a agent profile show` prints configured values for the selected profile. `a config get agent.profile` reads that profile, and `a config get agent.profile.<path>` reads a dot-separated path within it. The profile name is not part of the path; missing selections or paths have no fallback.

Profiles can store `agy` settings, but `a agent new --type` cannot launch that engine. Check [`docs/config-schema.json`](../config-schema.json) for the accepted profile structure and validation details.

## Temporary type overrides

`a agent profile override` temporarily replaces one type in the selected profile. For example, `a agent profile override sample-workflow --engine codex --model sample-model --reasoning-effort high --until 1d` replaces all three values for one day. The override replaces the type as a whole rather than merging with its profile values. Use `--clear` to remove it early; expired overrides are ignored during config loading, so the original profile values take effect without a background process.

`--until` accepts an RFC 3339 timestamp or a duration. `--until-reset codex` reads quota once and uses the reset time of the future Codex quota window with the highest usage; it fails if quota data or that window's reset time is unavailable. See `a agent profile --help` for command syntax.

See [work types](work-types.md) for how `--kind` labels a session and how configured names affect display.
