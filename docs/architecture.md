# Architecture

This document records command naming and module boundaries. The source tree is the reference for individual implementations.

## Command naming

Commands use nested scopes to group related actions:

```text
a [<scope>...] <action>
```

Scopes name a domain or resource; the final command names the operation. For example, `a agent new` starts an agent session and `a ai pr-draft submit` submits a pull request draft. Consult `a --help` for the current command tree and each command's `--help` for its arguments.

## Module structure

`src/cli.rs` defines the top-level CLI. Command groups and their feature modules live under `src/commands/`; shared external integrations live under `src/infra/`, and cross-cutting modules live under `src/shared/`.

Command handlers should delegate to `infra` or `shared` modules instead of holding substantial business logic. Keep domain errors near the module that owns them, and do not make one command depend on a sibling command. The `main()` entry point owns Tokio runtime creation.
