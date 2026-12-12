# Configuration

armyknife reads shared configuration from `~/.config/armyknife/`, or `$XDG_CONFIG_HOME/armyknife/` when `XDG_CONFIG_HOME` is set. It loads `*.yaml` and `*.yml` files directly in that directory in filename order. Subdirectories and files with other extensions are ignored. YAML symlinks are followed, so a private configuration file can be linked into the directory.

Each file overlays the files before it. Mapping values merge recursively; sequences and scalar values replace earlier values. Unknown keys are ignored and reported as warnings by `a config get`. See `a config get --help` for lookup syntax.

## Separate public and private settings

Keep tracked settings and private settings in separate files, then link the private file into the configuration directory:

```sh
ln -s /path/to/private/armyknife.yaml ~/.config/armyknife/private.yaml
```

Since files are loaded alphabetically, name the private file so it sorts after the files it should override.

## Environment overrides

Environment variables take priority over YAML for scalar values. Convert a dotted key path to uppercase, prefix it with `ARMYKNIFE_`, and separate path segments with `__`:

```sh
ARMYKNIFE_AGENT__AUTO_COMPACT__ENABLED=false
```

This sets `agent.auto_compact.enabled`. Values are parsed as YAML scalars. Lists and mappings cannot be set this way. Environment variables named `ARMYKNIFE_<NAME>` without `__` are ignored by the configuration overlay, so session and hook variables such as `ARMYKNIFE_SESSION_ID` are not mistaken for settings. `repos.*` and `orgs.*` entries are not addressable through this overlay. Organization names are case-sensitive, while the overlay lowercases every path segment, so it cannot safely address `orgs.*`.

## Repository and organization settings

Use `repos.<owner>/<repo>` for repository-specific values such as commit language, or settings consumed by external Git hooks. Use `orgs.<owner>` for organization defaults such as reviewers. Repository values take precedence over organization values where a feature supports both; see [PR reviews](github/pr-review.md) and [vibe mode](agent/vibe-mode.md) for feature behavior.

When `repos.*.language` is unset, armyknife uses `repo_language` from the repository's `.copier-answers.yml`; if that is unavailable, it uses `ja` for a private repository and `en` for a public repository.

For example, this sets the language used for commit and PR text in a sample repository:

```yaml
repos:
  example-org/example-repo:
    language: en
```

## Schema and feature settings

Add this comment to a YAML file to enable editor validation and completion:

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/fohte/armyknife/master/docs/config-schema.json
```

[`config-schema.json`](config-schema.json) defines available keys, types, and defaults. Use it as the reference instead of copying those lists into documentation. Configuration with behavior specific to a feature is documented with that feature, including [agent profiles](agent/profiles.md), [work types](agent/work-types.md), [session status and requests](agent/status-and-requests.md), and [GitHub review settings](github/pr-review.md).
